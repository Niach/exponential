//! Pure presentation helpers (unit-tested).

use super::*;

/// A Past row opened off its recorded transcript.
pub(crate) const REPLAY_BANNER: &str = "Replaying transcript…";

/// …and the same row when the run left nothing to replay (its workspace,
/// and with it the device journal, is gone).
pub(crate) const REPLAY_EMPTY_BANNER: &str = "No transcript for this session";

/// VAPP-171: the device-offline `Ended` with nothing to show — the empty
/// column's copy, byte-identical ×4 (web `steer-session-store.ts`, iOS
/// `historyStatus`, Android `historyStatus`).
pub(crate) fn device_offline_copy(label: Option<&str>) -> String {
    let label = label.map(str::trim).filter(|label| !label.is_empty()).unwrap_or("The device");
    format!("{label} is offline. The transcript lives on that machine.")
}

/// EXP-1294 — who may message and Stop a session: any team member when it
/// is SHARED, only its starter when it is private.
pub(crate) fn may_steer(row: &domain::rows::SessionRow, me: Option<&str>) -> bool {
    row.shared || (me.is_some() && row.user_id.as_deref() == me)
}

/// EXP-1294 — Stop: `sessions.stop` interrupts the session's turn through
/// the relay (a queued one simply ends). S-3: the composer stop-turn's
/// toasts read chats.json `copy.stopTurn`: a refusal = `failed` (+ the
/// reason), a stop no device got (`delivered: false`) = `notDelivered`.
/// Shared with the terminal strip's per-row stop.
pub(crate) fn stop_session(session_id: &str, cx: &mut App) {
    stop_sessions(vec![session_id.to_string()], cx);
}

/// [`stop_session`] over several sessions as ONE stop action (a root's
/// composer stopping its busy tree): every `sessions.stop` goes out, and the
/// outcome is at most one toast — the first refusal.
pub(crate) fn stop_sessions(session_ids: Vec<String>, cx: &mut App) {
    if session_ids.is_empty() {
        return;
    }
    let copy = &domain::chats::CHATS.copy.stop_turn;
    let Some(trpc) = crate::queries::trpc_client(cx) else {
        crate::toast::show_in_active_window(crate::toast::Toast::error(copy.failed.clone()), cx);
        return;
    };
    cx.spawn(async move |cx| {
        let results = cx
            .background_executor()
            .spawn(async move {
                session_ids
                    .iter()
                    .map(|session_id| api::sessions::stop(&trpc, session_id))
                    .collect::<Vec<_>>()
            })
            .await;
        let mut not_delivered = false;
        let mut failure = None;
        for result in results {
            match result {
                Ok(out) => not_delivered |= out.not_delivered(),
                Err(err) => {
                    failure.get_or_insert(err);
                }
            }
        }
        let copy = &domain::chats::CHATS.copy.stop_turn;
        let _ = cx.update(|cx| {
            let toast = match failure {
                Some(err) => {
                    let toast = crate::toast::Toast::error(copy.failed.clone());
                    match crate::action_error::action_error_description(&err) {
                        Some(description) => toast.description(description),
                        None => toast,
                    }
                }
                None if not_delivered => crate::toast::Toast::error(copy.not_delivered.clone()),
                None => return,
            };
            crate::toast::show_in_active_window(toast, cx);
        });
    })
    .detach();
}

/// Whether the active account's sync pipeline is currently calling itself
/// offline — the signal behind the shell's offline strip, reused here as the
/// "the network is back" edge.
pub(super) fn sync_offline(cx: &App) -> bool {
    sync::Store::try_global(cx)
        .map(|store| store.sync_status(cx).health == sync::SyncHealth::Offline)
        .unwrap_or(false)
}

/// Dial `session_id` over eNet straight to the device (this account's node
/// + `installs.forSession`; VAPP-43: the relay carries no session content, so
/// there is no fallback — no node reads as "no feed": the starting / ended
/// states). `None` when the steer runtime never came up or nobody is signed
/// in — the caller then renders the unavailable banner instead of a dead feed.
pub(super) fn spawn_viewer(
    session_id: &str,
    events_tx: flume::Sender<ViewerEvent>,
    cx: &mut App,
) -> Option<ViewerHandle> {
    let runtime = crate::steer_wiring::runtime(cx)?;
    let trpc = Arc::new(crate::queries::trpc_client(cx)?);
    let enet = crate::enet_wiring::active_node(cx).map(|install| {
        Arc::new(steer::InstallViewerSource { install, trpc }) as Arc<dyn steer::EnetViewerSource>
    });
    Some(steer::spawn_viewer(&runtime, enet, session_id.to_string(), events_tx))
}

// ---------------------------------------------------------------------------
// Pure presentation helpers (unit-tested)
// ---------------------------------------------------------------------------

/// What an engine phase means to this view. EXP-746 review UI-2: BOTH the
/// replayed edge and the seed taken on attach go through it, so a reopened tab
/// over a long-running session cannot end up in a different state than one
/// that watched the run from the start.
pub(crate) fn viewer_phase(phase: engine::EnginePhase) -> ViewerPhase {
    match phase {
        engine::EnginePhase::Connecting => ViewerPhase::Connecting,
        engine::EnginePhase::Live => ViewerPhase::Live,
        // EXP-758: a failed run is ended, and says WHY. The same text the
        // host's `EngineExit::error` produces, so a view that only ever saw
        // the feed reads exactly like one the host told directly.
        engine::EnginePhase::Failed(error) => ViewerPhase::Ended {
            outcome: Some(failure_banner(&error)),
        },
        engine::EnginePhase::Ended => ViewerPhase::Ended { outcome: None },
    }
}

/// The longest a failure reason may run in the banner. One line: a stderr
/// dump behind a `Failed` phase would push the composer off the screen.
pub(super) const FAILURE_BANNER_MAX: usize = 200;

/// What every failure line starts with, and what one with no reason at all
/// says instead. Both are the marks [`ended_banner`] recognises.
pub(super) const FAILURE_PREFIX: &str = "Session failed: ";
pub(crate) const FAILURE_FALLBACK: &str = "The session ended with an error.";

/// EXP-758: the banner an ACP run that DIED renders. Pure so the shaping (one
/// line, capped) is unit-tested; a blank reason still says the run FAILED,
/// because the exit callback only hands one over when it did (EXP-877: it
/// used to degrade to the plain "this session has ended" wording, which now
/// means the opposite — nothing at all).
pub(crate) fn failure_banner(error: &str) -> String {
    let flattened = error.split_whitespace().collect::<Vec<_>>().join(" ");
    if flattened.is_empty() {
        return FAILURE_FALLBACK.to_string();
    }
    format!(
        "{FAILURE_PREFIX}{}",
        steer::truncate(&flattened, FAILURE_BANNER_MAX)
    )
}

/// EXP-877 — the ONE line an ENDED run may still put over its transcript: a
/// real failure ([`failure_banner`]). Everything else an `Ended` phase can
/// carry is a publisher token off the wire (`exit:0`, `history` — how the
/// ROOM closed), which is not a sentence and not something a reader can act
/// on; and the plain "this session has ended" strip is gone with them,
/// because the header's status already says so on every transcript anybody
/// ever reopens. Pure, so the rule is a unit test rather than a screenshot.
pub(crate) fn ended_banner(outcome: Option<&str>) -> Option<String> {
    let outcome = outcome?;
    (outcome.starts_with(FAILURE_PREFIX) || outcome == FAILURE_FALLBACK)
        .then(|| outcome.to_string())
}

/// EXP-758: the engine emits `Failed(reason)` and THEN `Ended`, and the feed
/// closing can add a third plain end after both. A later, less specific end
/// must never erase the reason the first one carried.
pub(crate) fn merge_ended_phase(current: &ViewerPhase, next: ViewerPhase) -> ViewerPhase {
    match (current, &next) {
        (ViewerPhase::Ended { outcome: Some(_) }, ViewerPhase::Ended { outcome: None }) => current.clone(),
        _ => next,
    }
}

/// FEED-26 — the cheap "did the feed move?" probe behind the stale-activity
/// clock. Ids are monotonic, so an APPEND always changes the tail's id and a
/// splice its length; a REPLACED last row (a question resolving, a subagent
/// marker updating) changes the item itself. One tail clone per event costs
/// less than the event that produced it, and a mid-feed edit is deliberately
/// out of scope: it can only make the caption appear a beat early, never
/// hide a genuinely stalled run.
pub(crate) type FeedPulse = (usize, Option<FeedItem>);

/// #FEED-204 / #EXP-1729: an ended editor root's send: the move (team id,
/// app id, device id; `None` = a plain message) and the held Account /
/// Model picks.
pub(super) type EditorRevive = (Option<(String, String, String)>, Option<crate::launch_options::EditorPicks>);

/// `first` and what the channel already holds, in order, at most
/// [`DRAIN_BATCH_MAX`] events.
pub(super) fn next_batch(first: ViewerEvent, events: &flume::Receiver<ViewerEvent>) -> Vec<ViewerEvent> {
    std::iter::once(first).chain(events.try_iter().take(DRAIN_BATCH_MAX - 1)).collect()
}

pub(crate) fn feed_pulse(feed: &SteerFeed) -> FeedPulse {
    (feed.len(), feed.items().last().cloned())
}

/// EXP-848 — everything the working predicate reads, gathered so the rule
/// itself is a pure function one test can pin (the spinner, the Stop button
/// and the FEED-26 caption all go through [`is_working`], and a second copy
/// is how they drifted apart in the first place).
pub(crate) struct WorkingFacts {
    /// Nothing on screen yet — the synthetic row has nothing to sit under.
    pub empty_feed: bool,
    pub live: bool,
    pub row_ended: bool,
    /// The feed's latest-wins `turn` slot (default `ended`).
    pub turn_working: bool,
    /// A question card is waiting for an answer in THIS viewer.
    pub awaiting_input: bool,
    /// The synced row says the host parked the run (FEED-35).
    pub needs_input: bool,
    pub staging: bool,
    /// A rate-limit WALL is up (EXP-804/FEED-35 — the same rule the row's
    /// `blocked` column records).
    pub blocked: bool,
    pub compacting: bool,
}

/// EXP-848 — the ONE working predicate, identical on all four clients: the
/// agent is executing a turn and nothing is waiting, walled or compacting.
/// `turn_working` is the authority; every other field is a veto.
pub(crate) fn is_working(facts: &WorkingFacts) -> bool {
    !facts.empty_feed
        && facts.live
        && !facts.row_ended
        && facts.turn_working
        && !facts.awaiting_input
        && !facts.needs_input
        && !facts.staging
        && !facts.blocked
        && !facts.compacting
}

/// "2 of 3" / "3 questions" — the ask stepper's counter (web `askStepperView`).
/// `None` when the ask has a single step (no counter renders there).
pub(crate) fn ask_counter(position: Option<u32>, total: u32) -> Option<String> {
    if total <= 1 {
        return None;
    }
    Some(match position {
        Some(position) => format!("{position} of {total}"),
        None => format!("{total} questions"),
    })
}

/// EXP-785 — the collapsed tool-group caption over the group's tool rows:
/// the shared [`steer::tool_group_summary`] fed each call's contract kind
/// (`None` = `other`), its detail and whether it failed. Rows that are not
/// tool calls (none reach a tool run today) are skipped rather than counted.
pub(crate) fn tool_group_caption(items: &[&FeedItem]) -> String {
    let calls: Vec<steer::ToolCallSummary<'_>> = items
        .iter()
        .filter_map(|item| match &item.kind {
            FeedKind::Tool {
                detail,
                tool_kind,
                failed,
                ..
            } => Some(steer::ToolCallSummary {
                kind: tool_kind.map_or("other", steer::ToolKind::as_str),
                detail: detail.as_deref(),
                failed: *failed,
            }),
            _ => None,
        })
        .collect();
    steer::tool_group_summary(&calls)
}

/// EXP-948 — the caption a run of OUR OWN calls renders: the contract's plural
/// copy for the group's tool ("Reading 3 issues" while any call is in flight,
/// "Read 3 issues" once they all settled, plus "· N failed"). The shared
/// [`steer::exp_tool_group_caption`], fed the group's calls, ×4.
pub(crate) fn exp_tool_group_caption(items: &[&FeedItem]) -> String {
    // Every member, like the fixture replay in `steer::feed` — a non-tool
    // degrades inside `exp_tool_group_call` itself, so both read the same
    // group (release review R3).
    let calls: Vec<steer::ExpToolGroupCall<'_>> =
        items.iter().map(|item| item.exp_tool_group_call()).collect();
    steer::exp_tool_group_caption(&calls)
}

/// EXP-847 — what a subagent chip is NAMED: the spawning `Agent` call's own
/// `title` (what the model said this subagent is FOR) when it carried one,
/// else the agent TYPE, which is all codex, an external agent and every
/// pre-847 publisher have. Mirrored ×4.
pub(crate) fn subagent_label(title: Option<&str>, agent_type: &str) -> String {
    title
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| agent_type.trim())
        .to_string()
}

/// EXP-847 — the agent TYPE as a SECONDARY caption: shown only when the
/// title took the primary line, so a type-only chip never says its type twice.
pub(crate) fn subagent_type_caption(title: Option<&str>, agent_type: &str) -> Option<String> {
    let title = title.map(str::trim).filter(|title| !title.is_empty())?;
    let agent_type = agent_type.trim();
    (!agent_type.is_empty() && agent_type != title).then(|| agent_type.to_string())
}

/// The subagent group row's status caption — EXP-847: the state word plus the
/// SAME contract `toolGroupSummary` a collapsed tool group wears
/// (`running · read 3 files · 1 failed`), not the bare count of calls it used to
/// report. What the subagent DID is the interesting half, and the number alone
/// never said it. Mirrored ×4.
///
/// `tool_summary` is [`tool_group_caption`] over the subagent's own tool rows,
/// `None` when this feed holds none — a replay whose oldest subagent calls the
/// journal evicted (EXP-748) still knows the publisher's COUNT, so that is the
/// fallback rather than a silent "done".
pub(crate) fn subagent_caption(done: bool, tool_count: usize, tool_summary: Option<&str>) -> String {
    let state = if done { "done" } else { "running" };
    if let Some(summary) = tool_summary.map(str::trim).filter(|text| !text.is_empty()) {
        // The summary capitalises its first letter for a row of its own; here
        // it continues a sentence that starts with the state word.
        return format!("{state} · {}", lower_first(summary));
    }
    match tool_count {
        0 => state.to_string(),
        1 => format!("{state} · 1 tool call"),
        n => format!("{state} · {n} tool calls"),
    }
}

/// `Read 3 files` → `read 3 files` (see [`subagent_caption`]). ASCII-only by
/// design: every `toolGroupSummary` segment starts with an English verb.
pub(super) fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A question card's body folds behind "Show more" past this many lines
/// or characters (web `QuestionCard`'s `CLAMP_LINES` / `CLAMP_CHARS`).
/// #EXP-1888: chat message bubbles never fold; only card bodies do.
pub(super) const CARD_FOLD_LINES: usize = 6;
pub(super) const CARD_FOLD_CHARS: usize = 600;

/// A card body long enough to fold behind "Show more".
pub(super) fn card_clampable(text: &str) -> bool {
    text.encode_utf16().count() > CARD_FOLD_CHARS || text.split('\n').count() > CARD_FOLD_LINES
}

/// A folded card body shows its first [`CARD_FOLD_LINES`] lines.
pub(super) fn fold_height() -> Pixels {
    px(CARD_FOLD_LINES as f32 * theme::tokens::transcript::BODY_LINE_HEIGHT)
}

/// The composer's hint. EXP-724: the `/` menu is invisible until it is
/// typed, so the placeholder is the only hint it exists (every agent's catalog
/// is non-empty, which is why this is a constant here and a conditional on
/// web/Android). EXP-820 retired the per-card forks: a pending card hides the
/// composer and takes its free text inline. EXP-877 shortened it to the ONE
/// thing it has to teach — byte-identical with the web.
pub(crate) const COMPOSER_PLACEHOLDER: &str = "Type / for commands";

/// The element ids of one composer's controls — the session view's own,
/// or a host's ([`SteerSessionView::host_root_composer`]: the chat screen
/// and the agent channel name theirs, so captures and tests tell them apart).
/// EXP-1334: a running session's MCP pick as the "+" menu offers it.
#[derive(Clone, Debug, Default)]
pub(super) struct SessionMcp {
    /// `(id, name, blocked)`: the team's servers, greyed where the viewer
    /// has not connected.
    pub(super) servers: Vec<(String, String, bool)>,
    /// #EXP-1793: the same servers as THE composer MCP picker reads them
    /// (mark, host or command, the not-ready reason).
    pub(super) options: Vec<crate::launch_options::McpServerOption>,
    /// The session's pick (sorted ids).
    pub(super) picks: Vec<String>,
}

/// #EXP-1793: two MCP server picks hold the same servers (order aside).
pub(super) fn same_ids(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|id| b.contains(id))
}

/// EXP-1334: how many times the "+" menu's MCP row may be loaded before the
/// view gives up on it for good, and how long a failed load waits before
/// the next try.
pub(super) const MCP_LOAD_ATTEMPTS: u8 = 3;
pub(super) const MCP_RETRY_AFTER: Duration = Duration::from_secs(5);

/// EXP-1334: the option picks ahead of the synced row (web
/// `useSessionComposerOptions`' `Overrides`). `None` = read the row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct OptionPicks {
    /// `Some(None)` = the default effort was picked.
    pub(super) effort: Option<Option<String>>,
    pub(super) computer_use: Option<bool>,
}

impl OptionPicks {
    /// Take `input`'s picks (a later pick replaces an earlier one).
    pub(super) fn apply(&mut self, input: &api::sessions::ConfigureInput) {
        if let Some(effort) = input.effort.as_ref() {
            self.effort = Some(effort.clone());
        }
        if let Some(on) = input.computer_use {
            self.computer_use = Some(on);
        }
    }

    /// Drop the picks `made`, unless a later pick replaced them (web
    /// `dropSettled`).
    pub(super) fn drop_settled(&mut self, made: &OptionPicks) {
        if made.effort.is_some() && self.effort == made.effort {
            self.effort = None;
        }
        if made.computer_use.is_some() && self.computer_use == made.computer_use {
            self.computer_use = None;
        }
    }

    /// Drop every pick the synced row already says.
    pub(super) fn drop_matching(&mut self, row: &domain::rows::SessionRow) {
        if self.effort.as_ref() == Some(&row.effort) {
            self.effort = None;
        }
        if self.computer_use == Some(row.computer_use) {
            self.computer_use = None;
        }
    }
}

/// EXP-1334: one `sessions.configure` waiting its turn, with what to put
/// back if the server refuses it.
pub(super) struct QueuedConfigure {
    pub(super) input: api::sessions::ConfigureInput,
    /// The option picks this configure made (dropped again on failure).
    pub(super) picks: OptionPicks,
    /// The MCP pick this configure replaced (restored on failure).
    pub(super) previous_mcp: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ComposerIds {
    pub(crate) send: SharedString,
    pub(crate) attach: SharedString,
    pub(crate) model: SharedString,
    pub(crate) context: SharedString,
}

impl ComposerIds {
    /// The session view's own.
    pub(crate) fn session() -> Self {
        Self::new("steer-send", "steer-attach", "steer-model", "steer-context")
    }

    pub(crate) fn new(
        send: impl Into<SharedString>,
        attach: impl Into<SharedString>,
        model: impl Into<SharedString>,
        context: impl Into<SharedString>,
    ) -> Self {
        Self {
            send: send.into(),
            attach: attach.into(),
            model: model.into(),
            context: context.into(),
        }
    }
}

/// EXP-820 — whether the card keyboard (digits, ↑/↓, Enter) is live. A text
/// field that wants the keys wins: the inline answer field whenever it is
/// open, and the composer once it holds a draft or a `/` menu. With the
/// composer hidden (a card is pending) the view itself holds the keys.
pub(crate) fn keyboard_drives_card(
    card_pending: bool,
    inline_open: bool,
    composer_visible: bool,
    draft_empty: bool,
    slash_open: bool,
) -> bool {
    card_pending && !inline_open && (!composer_visible || (draft_empty && !slash_open))
}

/// EXP-873: the composer draft after a Stop hands the bar's unread text
/// back — an empty draft becomes the text, a draft in progress keeps its
/// place and the text lands after a blank line (web parity).
pub(super) fn restore_unread_to_draft(draft: &str, held: &str) -> String {
    if draft.trim().is_empty() {
        held.to_string()
    } else {
        format!("{draft}\n\n{held}")
    }
}

/// EXP-820 — whether a multi-question ask is OVER, so its stepper stops
/// waiting for a next step and its answered rows stop being editable. Web,
/// iOS and Android apply the same rule: the submit step (an `ask_id` card with
/// no `index`) resolved, or a one-step ask (`total` ≤ 1) with every numbered
/// step resolved, or any step dismissed.
pub(crate) fn ask_complete(items: &[&FeedItem]) -> bool {
    let cards = || items.iter().filter_map(|item| item.question());
    if cards().any(|card| card.dismissed) {
        return true;
    }
    if cards().any(|card| card.ask_id.is_some() && card.index.is_none() && card.resolved) {
        return true;
    }
    let numbered: Vec<&steer::feed::QuestionCard> =
        cards().filter(|card| card.index.is_some()).collect();
    let total = numbered
        .first()
        .and_then(|card| card.total)
        .unwrap_or(numbered.len() as u32);
    total <= 1 && !numbered.is_empty() && numbered.iter().all(|card| card.resolved)
}

/// EXP-1294 — the unanswered `question` / `plan` row whose `questionId` is
/// `question_id` (the newest, should a re-emission have posted two). Only
/// that: an engine ask with no row yet, while an agent's
/// `exponential_sessions_ask` card (no `questionId`) waits, used to fall
/// back onto the newest open card of its kind and stamp the engine's
/// answer into the tool card.
pub(super) fn card_row_id(messages: &[domain::rows::MessageRow], question_id: &str) -> Option<String> {
    messages
        .iter()
        .rev()
        .find(|message| {
            message.answered_at.is_none()
                && matches!(message.card_kind(), Some("question") | Some("plan"))
                && message.card.as_ref().and_then(|card| card.get("questionId")).and_then(serde_json::Value::as_str)
                    == Some(question_id)
        })
        .map(|message| message.id.clone())
}

/// EXP-820 — a plan card's LAST option is its reject ("No, keep planning"),
/// the one whose inline text is a change request.
pub(super) fn is_plan_reject(card: &steer::feed::QuestionCard, index: usize) -> bool {
    card.plan_mode && !card.options.is_empty() && index + 1 == card.options.len()
}

/// EXP-1294 — a card's answer as `sessions.answer` takes it: a plan picker
/// DECIDES (its last option is the reject, carrying the "keep planning"
/// note as `feedback`); a question answers with its free text, else the
/// picked labels.
pub(super) fn card_answer_input(
    card: &steer::feed::QuestionCard,
    message_id: String,
    keys: &[String],
    labels: &[String],
    text: Option<&str>,
    feedback: Option<String>,
) -> api::sessions::AnswerInput {
    if card.plan_mode {
        let rejected = keys.iter().any(|key| {
            card.options
                .iter()
                .position(|option| &option.key == key)
                .is_some_and(|index| is_plan_reject(card, index))
        });
        // The engine's plan picker has no fresh-context option (an
        // ExitPlanMode is a plain allow): a session-view approval is never
        // `fresh`.
        return api::sessions::AnswerInput {
            message_id,
            answer: None,
            decision: Some(if rejected { "rejected" } else { "approved" }.to_string()),
            fresh: None,
            feedback: feedback.filter(|_| rejected),
            ..Default::default()
        };
    }
    // EXP-1280: a multi-select's picks ride `answers` too (`answer` = the
    // labels joined, the compat string).
    let answers = (text.is_none() && card.multi_select).then(|| serde_json::json!(labels));
    api::sessions::AnswerInput {
        message_id,
        answer: Some(text.map_or_else(|| labels.join(", "), str::to_string)),
        answers,
        ..Default::default()
    }
}

/// EXP-820 — the inline field an option opens instead of answering, with its
/// placeholder: a question's free-text row ("Type something.") or a plan
/// card's reject row. `None` = the option answers directly. A multi-select's
/// rows only ever toggle (out of scope).
pub(super) fn inline_placeholder(card: &steer::feed::QuestionCard, index: usize) -> Option<&'static str> {
    if card.multi_select {
        return None;
    }
    if is_plan_reject(card, index) {
        return Some(PLAN_REJECT_PLACEHOLDER);
    }
    card.options
        .get(index)
        .filter(|option| option.free_text)
        .map(|_| FREE_TEXT_PLACEHOLDER)
}

/// EXP-788 — the option a plain digit keystroke names: `1`-`9` → `0..9`,
/// unmodified only (a ⌘-digit is the window's, a shifted one is punctuation).
pub(crate) fn answer_digit(keystroke: &gpui::Keystroke) -> Option<usize> {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function || modifiers.shift
    {
        return None;
    }
    let mut chars = keystroke.key.chars();
    let (Some(digit), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match digit.to_digit(10) {
        Some(n) if (1..=9).contains(&n) => Some(n as usize - 1),
        _ => None,
    }
}

/// EXP-818: how much of the transcript column a user bubble may take (web
/// `max-w-[85%]`), and the narrowest bubble worth drawing.
pub(super) const USER_BUBBLE_MIN_W: f32 = 48.;

/// The `config_state.options` id the footer's model pin reads (EXP-877 — the
/// only option the wire carries).
pub(super) const CONFIG_MODEL_ID: &str = "model";

/// What a message that could not leave says. One string, so the composer's
/// send and the footer's model pick report the same failure.
pub(super) const NOT_CONNECTED: &str = "The session is no longer connected";


/// EXP-877 — a model VALUE as the footer prints it: the picker's own label
/// for an alias this build knows (`opus` → `Opus`, byte-identical with
/// [`crate::coding_selects::MODEL_CHOICES`] and the web's `modelLabel`), else
/// the raw value with its first letter raised — a codex slug or a tier this
/// build has never heard of still reads as a name rather than as an id.
pub(crate) fn model_label(value: &str) -> String {
    if let Some((label, _)) = crate::coding_selects::MODEL_CHOICES
        .iter()
        .find(|(_, alias)| *alias == value)
    {
        return (*label).to_string();
    }
    if let Some((label, _)) = crate::coding_selects::CODEX_MODEL_CHOICES
        .iter()
        .find(|(_, slug)| !slug.is_empty() && *slug == value)
    {
        return (*label).to_string();
    }
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// EXP-818: whether a rate-limit report is a WALL worth a banner. Claude
/// files `allowed_warning` on every turn past ~75% of a window while it
/// keeps working — the Usage pill already shows that percentage, and a
/// "rate limited" banner over a run that is visibly working was wrong. Only
/// `rejected`, or a notice the agent itself wrote, is a banner. Web
/// `rateLimitBanner` twin.
pub(crate) fn rate_limit_is_wall(status: &str, message: Option<&str>) -> bool {
    // FEED-35: ONE rule with the row's `blocked` (the mapper) and the web.
    steer::rate_limit_is_wall(status, message)
}

/// EXP-784 — the rate-limit banner's two spans: the agent's message (or a
/// generic one) and, when the report named a reset, `resets in 2h 10m`
/// (EXP-818: relative, the usage cards' countdown — a clock reading `00:00`
/// looked like a zero). Two SEPARATE spans, never ` · `-joined: the message
/// is amber and truncates, the countdown stays muted and whole (the web
/// banner, exactly).
pub(crate) fn rate_limit_caption(
    message: Option<&str>,
    countdown: Option<String>,
) -> (String, Option<String>) {
    let message = message
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("Rate limit reached");
    (message.to_string(), countdown)
}

/// FEED-61: what a wall is scoped to. A usage window belongs to the ACCOUNT,
/// so a model switch never lifts it — another account does (the pill beside
/// it). Byte-identical ×4 (web `RATE_LIMIT_ACCOUNT_NOTE`).
pub(crate) const RATE_LIMIT_ACCOUNT_NOTE: &str = "per account";

/// The banner's muted span: the countdown when a reset is known, then the
/// scope — `resets in 2h 10m · per account`, or the bare note (web
/// `rateLimitDetail`).
pub(crate) fn rate_limit_detail(countdown: Option<String>) -> String {
    match countdown {
        Some(countdown) => format!("{countdown} · {RATE_LIMIT_ACCOUNT_NOTE}"),
        None => RATE_LIMIT_ACCOUNT_NOTE.to_string(),
    }
}


/// EXP-1259 #11 — a Work card's elapsed: from the call's start to its settle
/// `end`, or to `now` while it still runs. `None` without a start stamp (an
/// older publisher), or a finished call without its settle stamp.
pub(crate) fn work_elapsed_ms(
    start: Option<i64>,
    end: Option<i64>,
    running: bool,
    now: i64,
) -> Option<u64> {
    let start = start?;
    let end = if running { now } else { end? };
    Some(end.saturating_sub(start).max(0) as u64)
}

/// The workflow's elapsed when its call carries no stamps: the sum of its
/// phases' spans (each phase = its slowest settled lane; phases run in
/// sequence). `None` before any lane settled — the web's
/// `workflowElapsedMs`.
pub(super) fn workflow_span_ms(workflow: &steer::WorkflowState) -> Option<u64> {
    let mut spans: Vec<(Option<u32>, u64)> = Vec::new();
    for agent in &workflow.agents {
        let Some(duration) = agent.duration_ms else {
            continue;
        };
        match spans.iter_mut().find(|(phase, _)| *phase == agent.phase_index) {
            Some((_, span)) => *span = (*span).max(duration),
            None => spans.push((agent.phase_index, duration)),
        }
    }
    (!spans.is_empty()).then(|| spans.iter().map(|(_, span)| span).sum())
}

pub(super) fn now_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}
