package com.exponential.app.ui.session

import com.exponential.app.domain.isScriptCall
import com.exponential.app.domain.MessageDelivery
import com.exponential.app.domain.contentType
import com.exponential.app.ui.components.TranscriptLoadEarlierButton
import com.exponential.app.ui.components.EmptyState
import com.exponential.app.domain.EmptyStateCopy
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.input.key.key
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import com.exponential.app.domain.DetailChrome
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.components.FadeEdge
import com.exponential.app.ui.components.EdgeFade
import com.exponential.app.ui.components.InlineSpinner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.PaddingValues
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.AgentFeedRow
import com.exponential.app.domain.AgentRowClass
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.WorkflowState
import com.exponential.app.domain.workflowDuplicates
import com.exponential.app.domain.splitWorkflowToolRows
import com.exponential.app.domain.workingCaption
import com.exponential.app.domain.WorkingWriting
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.Chats
import com.exponential.app.ui.components.TranscriptDivider
import com.exponential.app.domain.TranscriptGap
import com.exponential.app.domain.activeQuestionIds
import com.exponential.app.domain.collectSubagents
import com.exponential.app.domain.FEED_WINDOW
import com.exponential.app.domain.FEED_WINDOW_STEP
import com.exponential.app.domain.groupFeedRows
import com.exponential.app.domain.label
import com.exponential.app.domain.liveToolRowId
import com.exponential.app.domain.rowClass
import com.exponential.app.domain.transcriptGap
import com.exponential.app.domain.locksCard
import com.exponential.app.domain.visibleSubagentTabs
import com.exponential.app.ui.components.AgentWorkingMark
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.JumpToBottomButton
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.domain.TranscriptGrouping
import com.exponential.app.ui.chat.MessageBubble
import com.exponential.app.ui.chat.SenderAvatar
import com.exponential.app.ui.chat.TranscriptBubbleRow
import com.exponential.app.ui.chat.authorLine
import com.exponential.app.ui.chat.hasTail
import com.exponential.app.ui.chat.FeedMarkerRow
import com.exponential.app.ui.chat.RelayBubble
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

// ── The feed ─────────────────────────────────────────────────────────────────

/** EXP-795 — the window anchor that means "the feed's first row, whatever it
 *  is": set when the reader asks for a page the feed does not hold yet, so a
 *  prepended page is inside the window the moment it lands. Below every real
 *  id (ids only ever count down at the front by a finite amount). */
private const val WINDOW_FROM_START = Long.MIN_VALUE

// ── EXP-787: the transcript's measure, rhythm and type steps ────────────────
//
// The ladder itself is `transcriptGap` in domain/AgentFeed.kt — ONE derivation,
// mirrored ×4. These are its Compose end: the dp per step, the reading measure
// a row is capped at, and the two type steps the transcript reads at. All five
// numbers come from the shared `DesignTokens.Transcript` group; none of them is
// spelled out at a call site.

/** The space a ladder step is worth. */
internal val TranscriptGap.dp: Dp
    get() = when (this) {
        TranscriptGap.Turn -> DesignTokens.Transcript.GapTurn.dp
        TranscriptGap.Block -> DesignTokens.Transcript.GapBlock.dp
        TranscriptGap.Tool -> DesignTokens.Transcript.GapTool.dp
        TranscriptGap.Default -> DesignTokens.Transcript.GapDefault.dp
        TranscriptGap.None -> 0.dp
    }

/** The transcript's reading measure — prose stops widening here however wide
 *  the window gets (landscape, a tablet, an unfolded foldable), instead of
 *  running a paragraph across the whole screen. */
private val TranscriptMaxWidth = DesignTokens.Transcript.MaxWidth.dp

/**
 * One row of the transcript: the gap ABOVE it, and its content held to
 * [TranscriptMaxWidth] and centred in whatever width is left. The screen's own
 * horizontal inset is outside this — the cap only bounds how wide a row may
 * get, never how narrow.
 */
@Composable
internal fun TranscriptRow(gap: TranscriptGap, content: @Composable () -> Unit) {
    TranscriptRow(gap.dp, content)
}

/** [TranscriptRow] with the gap in dp (#EXP-1736: two bubbles' group gap). */
@Composable
internal fun TranscriptRow(gap: Dp, content: @Composable () -> Unit) {
    ReadingColumn(modifier = Modifier.padding(top = gap), content = content)
}

/**
 * EXP-927: the transcript's reading column, on its own — [TranscriptMaxWidth]
 * centred in whatever width is left, inside the face's own horizontal inset.
 * The conversation tabs and every strip block above the composer (task list,
 * background tasks, waits, queue) take it too, so on a tablet they sit in the
 * SAME column as the rows they describe instead of running the panel's width.
 * On a phone it is a no-op: nothing is wider than the measure anyway, and the
 * gutter is the face's.
 */
@Composable
internal fun ReadingColumn(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Box(modifier = modifier.fillMaxWidth(), contentAlignment = Alignment.TopCenter) {
        Box(modifier = Modifier.widthIn(max = TranscriptMaxWidth).fillMaxWidth()) { content() }
    }
}

/** Prose in the transcript — narration, a sent message, a card's markdown.
 *  DERIVED from the markdown body style, so the family, the colour and every
 *  other document affordance stay exactly as they are and only the measure
 *  changes: this is a wall of agent prose, not an issue description. */
internal val TranscriptBodyStyle: TextStyle = MdStyle.body.copy(
    fontSize = DesignTokens.Transcript.BodySize.sp,
    lineHeight = DesignTokens.Transcript.BodyLineHeight.sp,
)

/** Everything the transcript says ABOUT the run — tool rows, group captions,
 *  the permission headline, "Working…". One step down from prose. */
@Composable
internal fun transcriptToolStyle(): TextStyle = MaterialTheme.typography.labelMedium.copy(
    fontSize = DesignTokens.Transcript.ToolSize.sp,
    lineHeight = DesignTokens.Transcript.ToolLineHeight.sp,
)

@Composable
internal fun ActivityFeed(
    feed: List<AgentFeedItem>,
    live: Boolean,
    /** Hoisted to the screen (EXP-656): the reader's scroll anchor, whether
     *  the feed auto-follows its tail, and the focused subagent tab. They
     *  outlive this composable so no placeholder flip can reset them. */
    listState: LazyListState,
    follow: Boolean,
    onFollowChange: (Boolean) -> Unit,
    agentTab: String?,
    onAgentTabChange: (String?) -> Unit,
    /** EXP-783: whether the DEVICE still holds transcript below this feed's
     *  first row, and the ask that fetches it. */
    onCanLoadEarlier: () -> Boolean = { false },
    onLoadEarlier: () -> Unit = {},
    /** EXP-389: show the trailing "Working…" indicator — the session is live
     *  and nothing waits on the user. */
    working: Boolean,
    /** EXP-850 (S5): the working row's caption inputs — the turn's start (the
     *  clock AND the verb's seed), its output tokens so far, and the caption
     *  of the running workflow, which REPLACES the verb while one runs. */
    /** EXP-1501: + the tool call whose input is streaming, if any.
     *  EXP-1521: a provider, read inside the working row only. */
    turnCaption: () -> WorkingTurn = { WorkingTurn(null, null, null) },
    workflowCaption: String? = null,
    /** EXP-850 (S5): whose brand mark pulses beside that caption. */
    workingAgent: String? = null,
    /** EXP-850 (S3): the workflow cards, latest-wins per id. Each one is drawn
     *  IN PLACE OF the `tool` row carrying the same id, never as a second
     *  row; its own settle folds into the card. */
    workflows: List<WorkflowState> = emptyList(),
    answerEnabled: Boolean,
    answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    answerLabels: Map<String, String>,
    /** (question, keys, text) — the option keys chosen on that card (a
     *  multi-select step sends all of them at once); `text` is the typed
     *  reply for a `freeText` option (EXP-513), else null. */
    onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
    /** EXP-820: (plan, reject key, feedback) — the plan's reject row sent
     *  WITH text: the key answers the card, the text is the next message. */
    onPlanFollowUp: (AgentFeedItem.Question, String, String) -> Unit,
    /** EXP-724: this run's agent (null = the default one) — a steered message
     *  whose first token is one of ITS catalog commands renders as a command
     *  pill instead of prose. */
    agent: String? = null,
    /** #EXP-1782: the bottom band's height. The host already ends this list
     *  at the band's top edge (nothing scrolls under it); a change re-pins a
     *  follower to the newest row. */
    bottomInset: Dp = 0.dp,
    /** EXP-1162: the header band the list's head scrolls under. */
    topInset: Dp = 0.dp,
    /** EXP-1162: the feed's leading row (an ended run's byline). */
    header: @Composable () -> Unit = {},
    /** THE ask dock (ask-dock.json): the card row waiting on the viewer,
     *  drawn in the composer's slot instead of here; null = none. */
    docked: AgentFeedRow? = null,
    /** EXP-1398: the session's own cards, where each draws ([renderCard]). */
    sessionCards: SessionCardSlots = SessionCardSlots.None,
    renderCard: @Composable (SessionTree.SessionChatRow) -> Unit = {},
    /** #NEW-146: the posted elicitation cards a question frame draws as
     *  ([renderCard]) instead of its bare options. */
    elicitationCards: ElicitationFeedCards = ElicitationFeedCards.None,
    /** #EXP-1736: who sent each row (null = no grouping: every row full). */
    senders: FeedSenders? = null,
    /** #FEED-237: the viewer's own pending bubbles at the very bottom
     *  (#EXP-1990: after the teammates' pending ones, which name their author). */
    ownTail: List<com.exponential.app.domain.MessageDelivery.Bubble> = emptyList(),
    onOwnAction: (com.exponential.app.domain.MessageDelivery.Bubble, com.exponential.app.domain.MessageDelivery.Action) -> Unit = { _, _ -> },
    /** #EXP-1943: the tree's call sessions (their reports draw as their cards). */
    calls: FeedCalls = FeedCalls.None,
    /** #EXP-2741 (transcript-grouping.json ASK INPUTS): a relayed child's
     *  ask draws THE origin card ([renderCard]) in place of its bubble. */
    askOrigins: FeedAskOrigins = FeedAskOrigins.None,
    /** #EXP-2741: a WAITING origin = THE decision card answered through
     *  these (`sessions.answer` on the origin id); null = [renderCard]. */
    askActions: com.exponential.app.ui.components.DecisionActions? = null,
) {
    // A card with a wire id stays answerable until it resolves; an id-less one
    // (a pre-EXP-249 desktop) is read-only (EXP-672).
    val activeQuestionIds = remember(feed) { activeQuestionIds(feed) }
    // Subagent groups, askId steppers and consecutive tool runs are all
    // render-time projections only — the flat feed stays the state.
    // EXP-783: the transcript keeps the WHOLE run, and this screen paints a
    // WINDOW over it. `windowFrom` is the id of the oldest rendered row — null
    // means the newest FEED_WINDOW rows, WINDOW_FROM_START the feed's own
    // first row whatever it is. An id rather than an index, so a byte-budget
    // eviction or a replay swap cannot slide the window under the reader.
    var windowFrom by remember { mutableStateOf<Long?>(null) }
    val windowStart = remember(feed, windowFrom) {
        val tail = maxOf(0, feed.size - FEED_WINDOW)
        val from = windowFrom ?: return@remember tail
        val at = feed.indexOfFirst { it.id >= from }
        minOf(if (at == -1) tail else at, tail)
    }
    // EXP-850 (S3): a `Workflow` tool row never collapses into a tool group —
    // it IS the card.
    val workflowIds = remember(workflows) { workflows.mapTo(mutableSetOf()) { it.id } }
    // EXP-895: the ONE row the transcript keeps EXPANDED — the last feed item
    // while it is an unsettled tool call, and only in a LIVE run (an ended run's
    // trailing unsettled row is history, not a tail). The rule is shared ×4.
    val liveRowId = remember(feed, live) { if (live) liveToolRowId(feed) else null }
    // #EDE-130 (find-in-chat.json): find in chat over the WHOLE loaded feed
    // plus the store's and the device's older hits (the chat's root only).
    val findSynced = LocalTranscriptFindSynced.current
    val transcriptFind = rememberTranscriptFind(
        find = com.exponential.app.ui.chat.LocalFindInChat.current,
        host = LocalTranscriptFindHost.current,
        feed = feed,
        workflowIds = workflowIds,
        liveRowId = liveRowId,
        agent = agent,
        canLoadEarlier = onCanLoadEarlier(),
        // #EXP-1975: the own tail drawn after the rows is loaded rows too.
        ownBubbles = ownTail,
        synced = findSynced?.synced,
    )
    val shownRows = remember(feed, windowStart, workflowIds, docked) {
        // #EXP-1772: a hidden marker (a system input the agent answered with
        // no reply) and a blank agent turn are no rows at all.
        dropHiddenFeedRows(
            splitWorkflowToolRows(groupFeedRows(feed, windowStart, workflowIds), workflowIds)
                .filterNot { docked != null && isSameAskRow(it, docked) },
            workflowIds,
        )
    }
    // #EXP-1943 (session-card.json THE LIVE CHAT): a call's FIRST report
    // relay = its call card, every later one of the same call nothing.
    val callFeed = remember(feed, calls) { feedCallFold(feed, calls.ids) }
    val rows = if (callFeed.hidden.isEmpty()) {
        shownRows.rows
    } else {
        shownRows.rows.filterNot { it is AgentFeedRow.Single && it.item.id in callFeed.hidden }
    }
    // The call cards' clock: ticks every second while a call runs.
    val callsRunning = calls.sessions.any { SessionTree.callRunning(it) }
    val callNow = androidx.compose.runtime.produceState(SessionTree.nowIso(), callsRunning) {
        value = SessionTree.nowIso()
        while (callsRunning) {
            delay(1_000)
            value = SessionTree.nowIso()
        }
    }
    val callCard: @Composable (String) -> Unit = { callId ->
        calls.sessions.firstOrNull { it.id == callId }?.let { call ->
            com.exponential.app.ui.chat.SessionCard(
                SessionTree.callCard(call, callFeed.summaries[callId], callNow.value),
                onClick = calls.onOpen?.let { open -> { open(callId) } },
                chevron = calls.onOpen != null,
            )
        }
    }
    // #EXP-1736 (transcript-grouping.json): the main stream's senders and
    // groups; the EXP-787 ladder keeps the gaps except between two bubbles.
    // ONE origin rule (data first): the feed's first prompt is the origin's
    // while the window holds the feed's start (nothing earlier on the device).
    val fromStart = windowStart == 0 && !onCanLoadEarlier()
    val feedLayouts = remember(rows, sessionCards, senders, agent, fromStart, workflowIds, callFeed, shownRows) {
        if (senders == null) {
            emptyMap()
        } else {
            feedTranscriptLayout(
                rows, sessionCards, senders, agent, fromStart = fromStart, workflowIds = workflowIds,
                callRows = callFeed.first.keys,
                checkInRows = shownRows.checkIns.keys,
            )
        }
    }
    // Cards whose tool row this window does not hold (see the tail items).
    val orphanWorkflows = remember(rows, workflows) {
        val shown = rows.flatMapTo(mutableSetOf()) { row ->
            when (row) {
                is AgentFeedRow.Single -> listOfNotNull((row.item as? AgentFeedItem.Tool)?.callId)
                is AgentFeedRow.ToolRun -> row.items.mapNotNull { it.callId }
                else -> emptyList()
            }
        }
        workflows.filter { it.id !in shown }
    }
    val canLoadEarlier = windowStart > 0 || onCanLoadEarlier()
    // THE Load earlier action (chats.json WINDOW): grow the window by a step,
    // and past the feed's own first row ask the device for an older page.
    val loadEarlierMessages = LocalLoadEarlierMessages.current
    val loadEarlier: () -> Unit = {
        loadEarlierMessages?.invoke()
        if (windowStart > 0) {
            windowFrom = feed[maxOf(0, windowStart - FEED_WINDOW_STEP)].id
        } else {
            // Past the feed's own first row: pin the window to the FRONT
            // before asking, so the page the device sends is inside it the
            // moment it lands (EXP-795).
            windowFrom = WINDOW_FROM_START
            onLoadEarlier()
        }
    }
    // EXP-356: conversation tabs — null is the main agent; a subagent id
    // focuses that agent's stream. Falls back to Main whenever the id
    // vanishes from the feed (an activity_reset replay). EXP-387: the strip
    // only shows the still-running subagents (plus the focused tab).
    val agents = remember(feed) { collectSubagents(feed) }
    val visibleTabs = remember(agents, agentTab) { visibleSubagentTabs(agents, agentTab) }
    val focused = visibleTabs.firstOrNull { it.subagentId == agentTab }
    // waiting-cards.json DEEP LINKS: THE pending jump into a card (a Needs you
    // row, a waiting chip, `?card=`), driven frame by frame: one older page
    // at a time until the card is loaded, its layout, the centre, the ring.
    // The main stream only: feed-header · load-earlier · the head cards · the
    // rows, each row carrying the cards its calls posted.
    val chatMessagesMore = LocalChatMessagesMore.current
    val deepLink = rememberDeepLink(
        listState = listState,
        request = LocalCardScrollRequest.current,
        indexOf = { id ->
            if (focused != null) {
                null
            } else {
                val lead = if (canLoadEarlier) 1 else 0
                val head = sessionCards.head.indexOfFirst { it.id == id }
                if (head >= 0) {
                    lead + head
                } else {
                    val at = rows.indexOfFirst { row -> sessionCards.after(row).any { it.id == id } }
                    val tail = sessionCards.tail.indexOfFirst { it.id == id }
                    when {
                        at >= 0 -> lead + sessionCards.head.size + at
                        // #EXP-2087: an open card after the last row.
                        tail >= 0 -> lead + sessionCards.head.size + rows.size + orphanWorkflows.size + tail
                        else -> null
                    }
                }
            }
        },
        more = { canLoadEarlier || chatMessagesMore },
        loadedMark = { listOf(feed.size, windowStart, rows.size, sessionCards.head.size, sessionCards.tail.size).hashCode() },
        page = loadEarlier,
        onTake = {
            onFollowChange(false)
            if (agentTab != null) onAgentTabChange(null)
        },
    )
    // #EDE-130: find in chat's landing = THE deep-link scroll path: page
    // older until the stop's row is loaded, centre it, ring it (an output
    // or an older stop).
    // #EXP-1975: the own tail's stops land on its item (the list's last but
    // the host's footer).
    val ownFindKeys = remember(ownTail) { ownTail.mapTo(HashSet(), ::ownBubbleFindKey) }
    val hasFeedFooter = LocalFeedFooter.current != null
    // #EXP-2051: the own tail is ONE list item holding every own bubble, so a
    // stop on one of them lands on THAT bubble (its place inside the item),
    // never the item's centre (75 own bubbles centred on their middle: every
    // stop "landed" on the same stretch).
    val ownTailItem = remember { arrayOfNulls<androidx.compose.ui.layout.LayoutCoordinates>(1) }
    val ownBubbleCoords = remember { HashMap<String, androidx.compose.ui.layout.LayoutCoordinates>() }
    val findTarget: (String) -> FindListTarget? = { key ->
        if (focused != null) {
            null
        } else {
            val total = listState.layoutInfo.totalItemsCount
            findListTarget(
                key, rows, transcriptFind.keys,
                lead = (if (canLoadEarlier) 1 else 0) + sessionCards.head.size,
                ownKeys = ownFindKeys,
                ownTailIndex = (total - 1 - (if (hasFeedFooter) 1 else 0)).takeIf { total > 0 },
            )
        }
    }
    val findLink = rememberDeepLink(
        listState = listState,
        request = transcriptFind.request,
        indexOf = { key -> findTarget(key)?.index },
        itemKeyOf = { key -> findTarget(key)?.itemKey },
        innerOf = { key -> findTarget(key)?.inner == true },
        spanOf = { key ->
            val item = ownTailItem[0]?.takeIf { it.isAttached }
            val bubble = ownBubbleCoords[key]?.takeIf { it.isAttached }
            if (item == null || bubble == null) {
                null
            } else {
                val top = item.localPositionOf(bubble, androidx.compose.ui.geometry.Offset.Zero).y.toInt()
                ItemSpan(top, bubble.size.height)
            }
        },
        // #EXP-1998: an older synced MESSAGE stop pages in by widening the
        // tail to it (loading older messages first); one the tail draws
        // outside the painted window grows the window.
        more = {
            val id = findSynced?.let { findMessageId(transcriptFind.request?.id) }
            when {
                id == null -> canLoadEarlier
                id in findSynced.shown -> windowStart > 0
                else -> findSynced.canPage(id)
            }
        },
        loadedMark = { listOf(feed.size, windowStart, rows.size, sessionCards.head.size, findSynced?.mark).hashCode() },
        page = {
            val id = findSynced?.let { findMessageId(transcriptFind.request?.id) }
            when {
                id == null -> loadEarlier()
                id in findSynced.shown -> windowFrom = feed[maxOf(0, windowStart - FEED_WINDOW_STEP)].id
                else -> findSynced.page(id)
            }
        },
        onTake = {
            onFollowChange(false)
            if (agentTab != null) onAgentTabChange(null)
        },
        reportSettled = false,
    )
    val findRing = findLink.ringing?.takeIf { transcriptFind.ring }
    // While a link is pending the transcript never follows its newest row.
    val following = follow && !deepLink.pending && !findLink.pending
    val followState = rememberUpdatedState(following)
    val linkPending = rememberUpdatedState(deepLink.pending || findLink.pending)
    // While the reader follows the tail the window may SLIDE with the stream
    // (invisible, and it keeps the projection bounded). The moment they scroll
    // up it stays pinned: rows vanishing above a reader is exactly the jump
    // this change exists to avoid.
    LaunchedEffect(following) { if (following) windowFrom = null }
    // THE ring: the card the link settled on wears the highlight.
    val ringing = deepLink.ringing
    val ringCard: @Composable (SessionTree.SessionChatRow) -> Unit = remember(ringing, renderCard) {
        { card -> CompositionLocalProvider(LocalCardHighlight provides ringing) { renderCard(card) } }
    }
    // A HOLDING lock counts as answered for stepper advance — a Sending lock
    // advances the stepper the moment the tap goes out (claude-TUI-snappy; web
    // parity). A Failed lock (5s no-ack timeout, EXP-334) does NOT: its step
    // re-surfaces with a retry hint.
    val answered = remember(answerStates) {
        answerStates.filterValues { it.locksCard() }.keys
    }
    // EXP-1175: the card inputs, shared with the chat's pending cards.
    // EXP-1521: one instance per input change, so the card rows can skip.
    // #NEW-146: read through a state, so a fresh card lambda never re-keys the cards.
    val elicitationRender = rememberUpdatedState(ringCard)
    val cards = remember(answered, activeQuestionIds, answerEnabled, answerStates, answerLabels, onAnswer, onPlanFollowUp, elicitationCards) {
        AnswerCards(
            answered = answered,
            activeQuestionIds = activeQuestionIds,
            answerEnabled = answerEnabled,
            answerStates = answerStates,
            answerLabels = answerLabels,
            onAnswer = onAnswer,
            onPlanFollowUp = onPlanFollowUp,
            elicitationCards = elicitationCards,
            renderCard = { card -> elicitationRender.value(card) },
        )
    }

    // steer-enet.json REPLAY TAIL: a reader who scrolls within one viewport
    // of the transcript's top pages older events in, the same action as the
    // button (no new UI). Re-armed whenever the window or the feed's first
    // row moves, so a reader still near the top keeps paging.
    val loadEarlierState = rememberUpdatedState(loadEarlier)
    val firstFeedId = feed.firstOrNull()?.id
    LaunchedEffect(listState, windowStart, firstFeedId, canLoadEarlier, focused == null) {
        if (!canLoadEarlier || focused != null) return@LaunchedEffect
        snapshotFlow {
            val info = listState.layoutInfo
            nearTranscriptTop(
                firstVisibleIndex = listState.firstVisibleItemIndex,
                visibleCount = info.visibleItemsInfo.size,
                // Only a reader who LEFT the bottom (a drag up): a short,
                // pinned transcript never pages by itself.
                scrolledUp = !followState.value && listState.canScrollForward,
            )
        }.distinctUntilChanged().collect { near ->
            // A pending deep link pages ONE page at a time itself.
            if (near && !linkPending.value) loadEarlierState.value()
        }
    }

    // Only user drags flip follow-mode; programmatic scrolls keep it.
    // EXP-529 batch: "at the bottom" carries slack — the pixel-exact
    // canScrollForward check dropped follow-mode (and surfaced the "Jump to
    // bottom" chip) while the list sat a few px shy of the true bottom, which
    // visually IS the bottom. Near-bottom counts as bottom, so the chip only
    // appears after a real scroll-up and hides again within the same slack.
    // #EXP-1383: the chats' slack (chats.json `transcript.followSlack`), so
    // the run view and a chat show THE jump button at the same scroll.
    // #EXP-2520 chats.json FOLLOW: every decision is `transcriptFollow`'s.
    val follower = rememberTranscriptFollower()
    val followSlackPx = follower.slackPx
    val jumpScope = rememberCoroutineScope()
    // EXP-1521: leaving the bottom drops follow at once, but reaching it only
    // re-arms follow once the scroll SETTLES: re-arming mid-drag fired the
    // re-pin below while the finger was still down and yanked the list.
    LaunchedEffect(listState, followSlackPx) {
        var wasScrolling = false
        snapshotFlow { listState.isScrollInProgress to listState.isNearBottom(followSlackPx) }
            .distinctUntilChanged()
            .collect { (scrolling, nearBottom) ->
                // A deep link's own scrolls never re-arm follow.
                if (linkPending.value) {
                    wasScrolling = scrolling
                    return@collect
                }
                if ((scrolling && !nearBottom) || (!scrolling && wasScrolling)) {
                    val decision = follower.scrolled(listState.bottomDistance(), down = listState.lastScrolledForward)
                    onFollowChange(decision.follow)
                }
                wasScrolling = scrolling
            }
    }
    // #EXP-2520: rows landing off the tail count into THE hint (the
    // reader's position stays: nothing below scrolls unless following);
    // the reader's own send (a new own bubble) follows from anywhere.
    // Counted past the last row seen (by id), so a replay swapping the
    // whole feed never reads as arrivals.
    val lastRowId = rows.lastOrNull()?.id
    // #EXP-3020: a press on THIS device is an outbox entry; the viewer's
    // message from elsewhere (spoken on an ARC, another computer) and a
    // teammate's arrive as rows and never move a reader further up.
    val lastOwnKey = ownTail.lastOrNull { it.clientId != null }?.key
    val seen = remember { arrayOfNulls<Any>(2) }
    val seenOwn = remember { HashSet<String>() }
    LaunchedEffect(lastRowId, lastOwnKey) {
        val prevRow = seen[0] as Long?
        val first = seen[1] == null
        seen[0] = lastRowId
        seen[1] = true
        val sent = !first && lastOwnKey != null && lastOwnKey !in seenOwn
        ownTail.mapTo(seenOwn) { it.key }
        if (sent) {
            follower.send()
            onFollowChange(true)
            return@LaunchedEffect
        }
        if (first || prevRow == null || lastRowId == prevRow) return@LaunchedEffect
        val at = rows.indexOfLast { it.id == prevRow }
        if (at >= 0 && at < rows.size - 1) {
            follower.rows(rows.size - 1 - at, following = followState.value, held = linkPending.value)
        }
    }
    LaunchedEffect(follow) { if (follow) follower.followed() }
    // Keyed on feed.size (not rows.size) — a growing trailing tool run adds
    // feed items without adding rows. scrollToItem alone lands on the last
    // item's TOP, which for a long message is nowhere near the end — the
    // scrollBy finishes the scroll to the true bottom (EXP-197). agentTab is a
    // key too: switching conversations re-pins to the newest event (EXP-356),
    // and `working` re-pins when the EXP-389 footer appears/disappears.
    LaunchedEffect(feed.size, following, agentTab, working, orphanWorkflows.size, ownTail.size) {
        val visible = if (focused != null) {
            focused.items.size + 1
        } else {
            rows.size + orphanWorkflows.size + sessionCards.tail.size + (if (working) 1 else 0) +
                (if (ownTail.isNotEmpty()) 1 else 0)
        }
        if (following && visible > 0) {
            listState.scrollToItem(visible - 1)
            listState.scrollBy(1_000_000f)
        }
    }

    val feedFooter = LocalFeedFooter.current
    // #PERF-9: the FIRST layout of a following feed starts at its newest row.
    // Started at index 0 it composed and measured the window's oldest rows
    // (never on screen) before the re-pin above moved to the end; requested
    // here, in composition, the first measure already lands on the end.
    val firstPin = remember(listState) { booleanArrayOf(false) }
    if (!firstPin[0] && following && focused == null && rows.isNotEmpty()) {
        firstPin[0] = true
        if (listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset == 0) {
            val count = (if (canLoadEarlier) 1 else 0) + sessionCards.head.size + rows.size +
                orphanWorkflows.size + sessionCards.tail.size + (if (working) 1 else 0) +
                (if (ownTail.isNotEmpty()) 1 else 0) +
                (if (feedFooter != null) 1 else 0)
            listState.requestScrollToItem(count - 1, Int.MAX_VALUE / 2)
        }
    }
    // EXP-1162: the bottom band grew or shrank (a banner, the queue, the
    // keyboard's composer), so the list did — a follower stays on the true end.
    LaunchedEffect(bottomInset) {
        if (following) listState.scrollBy(1_000_000f)
    }
    // EXP-1316: a follower sits on the TRUE end whatever moved it off: the
    // newest row growing after its first layout (a card's markdown, a late
    // option row) or the pinned band (the Tasks panel, the composer)
    // changing height. Whenever the list could still scroll forward while
    // following and nobody drags, it re-pins, so the newest row always
    // clears what is pinned at the bottom.
    LaunchedEffect(listState) {
        snapshotFlow {
            followState.value && !listState.isScrollInProgress && listState.canScrollForward
        }.collect { behind -> if (behind) listState.scrollBy(1_000_000f) }
    }

    // Only composed once real activity has arrived (the placeholder states are
    // siblings). EXP-1175: the `agent-feed` tag moved to the Run face body.
    Column(modifier = Modifier.fillMaxSize()) {
        // N-11: no status row; the subagent tabs stay put above the list
        // (under the header band, not beneath it); the list starts below.
        Spacer(Modifier.height(topInset))
        // S-3: who started the session stays pinned over the transcript (web
        // `InPlaceSession`'s header, desktop's), it never scrolls away.
        header()
        if (visibleTabs.isNotEmpty()) {
            AgentTabStrip(
                agents = visibleTabs,
                selected = focused?.subagentId,
                onSelect = { id ->
                    onAgentTabChange(id)
                    onFollowChange(true)
                },
            )
        }
        Box(modifier = Modifier.fillMaxWidth().weight(1f)) {
        CompositionLocalProvider(
            LocalFindPaint provides transcriptFind.paint,
            LocalFindOpenGroups provides transcriptFind.openGroups,
        ) {
        LazyColumn(
            state = listState,
            modifier = Modifier.fillMaxSize().detailHazeSource(),
            // Bottom-anchored: a short feed sits above the input bar, not at
            // the top of the screen.
            verticalArrangement = Arrangement.Bottom,
            contentPadding = PaddingValues(
                top = 8.dp,
                bottom = 8.dp,
            ),
        ) {
            if (focused != null) {
                // EXP-356: the focused subagent's conversation — its
                // delegation summary, then (EXP-773) its prose, the turns
                // addressed to it and its tool calls, in publish order.
                item(key = "agent-summary") {
                    TranscriptRow(TranscriptGap.None) {
                        SubagentWorkCard(run = focused, onOpen = null)
                    }
                }
                if (focused.items.isEmpty()) {
                    item(key = "agent-empty") {
                        EmptyState(EmptyStateCopy.transcript)
                    }
                } else {
                    val laneRows = subagentLaneRows(focused, workflowIds)
                    // #EXP-1736: the same grouping as the main stream, the
                    // subagent as the chat's own sender.
                    val laneLayouts = laneTranscriptLayout(laneRows, focused)
                    itemsIndexed(
                        laneRows,
                        key = { _, laneRow -> laneRow.id },
                        contentType = { _, laneRow -> laneRow.contentType },
                    ) { index, _ ->
                        SubagentLaneItem(laneRows, index, laneLayouts, focused, liveRowId = liveRowId, live = live, working = working)
                    }
                }
            } else {
            if (canLoadEarlier) {
                item(key = "load-earlier") {
                    // THE Load earlier ×4 (chats.json WINDOW), shared with the chats.
                    TranscriptLoadEarlierButton(onClick = loadEarlier)
                }
            }
            // EXP-1398: the session cards whose call is not in the feed.
            items(sessionCards.head, key = { "session-card-${it.id}" }, contentType = { "session-card" }) { card ->
                SessionCardRow(card, ringCard)
            }
            // EXP-787: the row's space comes from the row BEFORE it — the one
            // gap ladder, shared with web, iOS and the desktop. Keys stay the
            // row ids: the follow/scroll logic is anchored on them.
            // EXP-1521: a contentType per row kind, so a scrolled-off slot is
            // reused by a row of the same shape instead of rebuilt.
            itemsIndexed(rows, key = { _, row -> row.id }, contentType = { _, row -> row.contentType }) { index, row ->
                val feedLayout = feedLayouts[row.id]
                val layout = feedLayout?.layout
                // #EDE-130: an output or an older stop rings its row.
                Column(modifier = Modifier.findRing(findRing != null && findRowHolds(row, findRing, transcriptFind.keys))) {
                TranscriptRow(
                    if (feedLayout?.groupGap == true) {
                        layout?.gap?.dp ?: 0.dp
                    } else {
                        transcriptGap(rows.getOrNull(index - 1)?.rowClass, row.rowClass).dp
                    },
                ) {
                    TranscriptBubbleRow(
                        layout = layout?.copy(gap = 0),
                        avatar = { layout?.sender?.let { SenderAvatar(it, user = senders?.memberOf(it)) } },
                    ) {
                    when (row) {
                        is AgentFeedRow.ToolRun -> ToolGroupRow(
                            items = row.items,
                            liveTail = liveRowId != null && row.items.last().id == liveRowId,
                        )
                        // EXP-916: a run of edits is ONE card, one row per
                        // path, the live one open with its patch inline.
                        is AgentFeedRow.Edits -> EditedFilesCard(
                            items = row.items,
                            liveItemId = liveRowId,
                        )
                        // EXP-948: a run of consecutive calls to ONE of our own
                        // MCP tools is ONE captioned row ("Read 3 issues") —
                        // our tools never hide inside "N other tools".
                        is AgentFeedRow.ExpRun -> ExpToolGroupRow(items = row.items)
                        // EXP-1324: a subagent is its Trace line (the duration
                        // as the outline badge); its rows are its own tab's,
                        // which the line opens.
                        is AgentFeedRow.SubagentRun -> SubagentLineRow(
                            run = row,
                            live = live,
                            onOpen = {
                                onAgentTabChange(row.subagentId)
                                onFollowChange(true)
                            },
                        )
                        is AgentFeedRow.QuestionStepper -> AnswerCardRow(row, cards)
                        is AgentFeedRow.Single -> when (val item = row.item) {
                            // #VAPP-258: the live tail is the reply being written.
                            is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(item.text)) {
                                // #EXP-2067: a row is FINAL once another row
                                // follows it or its turn has ended.
                                val streaming = working && index == rows.lastIndex
                                ExpressNarration(item, final = !streaming, author = layout.authorLine(), tail = layout.hasTail()) { text, last ->
                                    // #EXP-1888: the whole reply, never folded.
                                    MarkdownView(
                                        text,
                                        softBreaksAsNewlines = true,
                                        streaming = streaming && last,
                                        // #EDE-130: find in chat's marks.
                                        highlight = LocalFindPaint.current?.highlightOf(item.id),
                                    )
                                }
                            } else {
                                Unit
                            }
                            is AgentFeedItem.ApiError -> ApiErrorRow(item.message, item.errorType)
                            // EXP-850 (S3): the `Workflow` call renders as its
                            // card — name, phases, agents, summary — and never
                            // as a tool row beside it.
                            is AgentFeedItem.Tool ->
                                when (val workflow = workflows.firstOrNull { it.id == item.callId }) {
                                    // EXP-916: such a call may still CARRY a
                                    // patch (an edit tagged with a workflow).
                                    // The card is the only place a patch
                                    // renders now, so a one-member card draws
                                    // it rather than a row that drops it.
                                    // #EXP-2297: a script's patch stays on its Script card.
                                    null -> if (!item.diff.isNullOrEmpty() && !item.isScriptCall) {
                                        EditedFilesCard(
                                            items = listOf(item),
                                            liveItemId = liveRowId,
                                        )
                                    } else {
                                        ToolRow(item, live = item.id == liveRowId)
                                    }
                                    else -> WorkflowWorkCard(
                                        workflow = workflow,
                                        duplicates = workflowDuplicates(feed, workflow.id),
                                        onOpenAgent = { id ->
                                            onAgentTabChange(id)
                                            onFollowChange(true)
                                        },
                                    )
                                }
                            // EXP-856: a second copy of a live agent, inline —
                            // a workflow's own duplicates render under its card.
                            is AgentFeedItem.DuplicateAgent -> DuplicateAgentRow(item)
                            is AgentFeedItem.UserMessage -> {
                                // Session 58cb32df (chats.json): a person's
                                // `/new` or `/compact` line is the centred
                                // divider pill, never a bubble.
                                val divider = Chats.commandDivider(item.text)
                                // EXP-724: a steered catalog command reads as one.
                                val command =
                                    SlashCommands.commandFor(item.text, agent)
                                val time = item.at?.let(::feedClock)
                                // #EXP-1772: a system input = THE inline marker.
                                val input = TranscriptGrouping.feedInput(item.text)
                                // #EXP-1873 + #FEED-317: a quiet tick (or a
                                // run of them) = ONE tool-group line.
                                val checkIns = shownRows.checkIns[row.id]
                                val callId = callFeed.first[item.id]
                                // #EXP-2067: a press's input = its body's bubble, else THE marker.
                                // #EXP-2075: a teammate's press (the synced tail) is member-worded.
                                val memberLine = TranscriptGrouping.memberInputOf(item.text)
                                val action = com.exponential.app.domain.ChatExpress.parseActionInput(memberLine?.body ?: item.text)
                                val presser = memberLine?.takeIf { action != null && it.userId != senders?.viewerId }
                                when {
                                    // #EXP-1943: a call's report relay = THE call card.
                                    callId != null -> callCard(callId)
                                    action != null && action.body.isBlank() ->
                                        FeedMarkerRow(
                                            com.exponential.app.domain.ChatExpress.actionMarker(
                                                action.card.name,
                                                presser?.let { senders?.members?.get(it.userId)?.name?.takeIf(String::isNotBlank) ?: it.name },
                                            ),
                                            testTag = "express-action-marker",
                                        )
                                    action != null && presser != null && layout?.side == TranscriptGrouping.Side.Other -> MessageBubble(
                                        own = false,
                                        time = time,
                                        author = layout.authorLine(),
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(action.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    action != null -> MessageBubble(
                                        own = true,
                                        time = time,
                                        status = com.exponential.app.domain.MessageDelivery.State.Read,
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(action.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    checkIns != null -> com.exponential.app.ui.chat.ScheduleTicksRow(
                                        ticks = checkIns.map { at -> at?.let(::feedClock) },
                                    )
                                    divider != null -> TranscriptDivider(divider, time)
                                    command != null -> CommandRow(command, item.text)
                                    input is TranscriptGrouping.FeedInput.Marker -> FeedMarkerRow(input.label)
                                    // #EXP-1990 (MEMBER INPUTS): a teammate's
                                    // line in a team agent's group chat: THE
                                    // bubble left under their avatar and name,
                                    // holding the body alone.
                                    layout?.side == TranscriptGrouping.Side.Other &&
                                        layout.sender?.kind == TranscriptGrouping.SenderKind.Member &&
                                        input is TranscriptGrouping.FeedInput.Member -> MessageBubble(
                                        own = false,
                                        time = time,
                                        author = layout.authorLine(),
                                        tail = layout.hasTail(),
                                    ) { UserMessageBody(input.body, LocalFindPaint.current?.highlightOf(item.id)) }
                                    layout?.side == TranscriptGrouping.Side.Other -> {
                                        // #EXP-1736: a parent's / child's message
                                        // = that session's bubble (its body);
                                        // #EXP-1772: a relay, its name above,
                                        // only the name opens it; #FEED-238:
                                        // it folds like every bubble.
                                        val link = layout?.sender?.link
                                        val open = senders?.onOpen
                                        val relay = (input as? TranscriptGrouping.FeedInput.Relay)
                                            ?.takeIf { it.sessionId == link }
                                        // #EXP-2741 (ASK INPUTS): a child's forwarded
                                        // ask = THE origin card under the relay's
                                        // name, else its bubble without the agent lines.
                                        val ask = relay?.takeIf { !it.report }?.let { TranscriptGrouping.askInput(it.body) }
                                        val askRelay = relay?.takeIf { ask != null }
                                        val origin = askRelay?.let { r -> remember(r, askOrigins) { askOrigins.cardFor(r) } }
                                        val onOpenRelay = if (link != null && open != null) ({ open(link) }) else null
                                        if (origin != null) {
                                            com.exponential.app.ui.chat.RelayCard(
                                                author = layout.authorLine(),
                                                onOpen = onOpenRelay,
                                            ) {
                                                // Waiting = THE decision card (web DecisionCard);
                                                // answered = the Conversation's compact row.
                                                val waiting = askActions?.let {
                                                    com.exponential.app.ui.components.waitingDecisionAsks(listOf(origin), sessionName = { askRelay?.name }).firstOrNull()
                                                }
                                                if (waiting != null && askActions != null) {
                                                    androidx.compose.runtime.key(waiting.id) {
                                                        com.exponential.app.ui.components.DecisionCardView(waiting, askActions)
                                                    }
                                                } else {
                                                    renderCard(origin)
                                                }
                                            }
                                        } else RelayBubble(
                                            author = layout.authorLine(),
                                            time = time,
                                            onOpen = onOpenRelay,
                                            tail = layout.hasTail(),
                                        ) { UserMessageBody(ask?.text ?: relay?.body ?: item.text, LocalFindPaint.current?.highlightOf(item.id)) }
                                    }
                                    // #FEED-237: the live echo of the person's
                                    // turn = processed into the session (two checks).
                                    else -> MessageBubble(
                                        own = true,
                                        time = time,
                                        status = com.exponential.app.domain.MessageDelivery.State.Read,
                                        tail = layout.hasTail(),
                                    ) {
                                        // #EXP-1990: the viewer's own member input = its body.
                                        UserMessageBody(
                                            (input as? TranscriptGrouping.FeedInput.Member)?.body ?: item.text,
                                            LocalFindPaint.current?.highlightOf(item.id),
                                        )
                                    }
                                }
                            }
                            is AgentFeedItem.Compaction -> CompactionMarkerRow()
                            // EXP-1324: the reasoning line; open only while
                            // the run lives.
                            is AgentFeedItem.Thought -> ThoughtRow(item, running = live && !item.ended)
                            is AgentFeedItem.Permission -> PermissionRow(
                                tool = item.tool,
                                detail = item.detail,
                                // The reply-to-continue hint only while the prompt
                                // is plausibly still up: live session, trailing row.
                                showHint = live && row.id == rows.last().id,
                            )
                            // Unreachable in practice — groupFeedRows folds every
                            // subagent marker into a SubagentRun — kept for `when`
                            // exhaustiveness.
                            is AgentFeedItem.Subagent -> SubagentLineRow(
                                live = live,
                                run = AgentFeedRow.SubagentRun(
                                    id = item.id,
                                    subagentId = item.subagentId,
                                    agentType = item.agentType,
                                    completed = item.completed,
                                    detail = item.detail,
                                    title = item.title,
                                    items = emptyList(),
                                ),
                                onOpen = {},
                            )
                            is AgentFeedItem.Question -> AnswerCardRow(row, cards)
                        }
                    }
                    }
                }
                // EXP-1398: the session cards the row's calls posted.
                for (card in sessionCards.after(row)) SessionCardRow(card, ringCard)
                }
            }
            // EXP-850 (S3): a card whose `Workflow` tool row is not in the
            // rendered window (evicted, or below it) still has to be seen —
            // it lands at the tail as a row of its own rather than taking its
            // agents and its warnings down with it.
            if (orphanWorkflows.isNotEmpty()) {
                items(orphanWorkflows, key = { "workflow-${it.id}" }, contentType = { "workflow" }) { workflow ->
                    TranscriptRow(TranscriptGap.Tool) {
                        WorkflowWorkCard(
                            workflow = workflow,
                            duplicates = workflowDuplicates(feed, workflow.id),
                            onOpenAgent = { id ->
                                onAgentTabChange(id)
                                onFollowChange(true)
                            },
                        )
                    }
                }
            }
            // #EXP-2087 (ask-dock.json `tail`): an open card with no call
            // in the feed draws after the last row, never above the first.
            items(sessionCards.tail, key = { "session-card-${it.id}" }, contentType = { "session-card" }) { card ->
                SessionCardRow(card, ringCard)
            }
            // #EXP-1943: a RUNNING call with no report in the loaded feed
            // draws its card after the feed's last row.
            val pendingCalls = calls.sessions.filter { SessionTree.callRunning(it) && it.id !in callFeed.reported }
            if (pendingCalls.isNotEmpty()) {
                items(pendingCalls, key = { "call-card-${it.id}" }, contentType = { "session-card" }) { call ->
                    TranscriptRow(TranscriptGap.Block) { callCard(call.id) }
                }
            }
            // EXP-389: the agent-is-busy footer under the newest event (iOS
            // parity) — main conversation only, subagent chips carry their
            // own spinner.
            if (working) {
                item(key = "working-indicator") {
                    TranscriptRow(
                        transcriptGap(rows.lastOrNull()?.rowClass, AgentRowClass.Tool),
                    ) {
                        val turn = turnCaption()
                        // #EXP-1736: the agent's work sits in its bubble column.
                        WorkingIndicatorRow(
                            modifier = if (senders != null) {
                                Modifier.padding(start = (TranscriptGrouping.Layout.AVATAR + TranscriptGrouping.Layout.AVATAR_GAP).dp)
                            } else {
                                Modifier
                            },
                            startedAt = turn.startedAt,
                            tokens = turn.tokens,
                            writing = turn.writing,
                            workflowCaption = workflowCaption,
                            agent = workingAgent,
                        )
                    }
                }
            }
            // #FEED-237 (message-delivery.json ORDER): the viewer's own rows
            // the device has not consumed, then the outbox entries.
            if (ownTail.isNotEmpty()) {
                item(key = OWN_TAIL_ITEM_KEY, contentType = "own-tail") {
                    // #EXP-2051: each bubble's place inside the item (find
                    // in chat lands on the bubble) and the ring of an own stop.
                    val ownLanding = remember(findRing, ownFindKeys) {
                        FindBubbleLanding(findRing?.takeIf { it in ownFindKeys }) { key, coordinates -> ownBubbleCoords[key] = coordinates }
                    }
                    Box(Modifier.fillMaxWidth().onGloballyPositioned { ownTailItem[0] = it }) {
                        CompositionLocalProvider(LocalFindBubbleLanding provides ownLanding) {
                            TranscriptRow(TranscriptGap.Turn) {
                                com.exponential.app.ui.chat.OwnTailBubbles(
                                    ownTail,
                                    onOwnAction,
                                    viewerId = senders?.viewerId,
                                    members = senders?.members.orEmpty(),
                                )
                            }
                        }
                    }
                }
            }
            // #EXP-1732: the host's rows at the end of the main transcript
            // (a chat root's settled suggestions card).
            if (feedFooter != null) {
                item(key = "feed-footer") {
                    TranscriptRow(TranscriptGap.None) { feedFooter() }
                }
            }
            }
        }
        }
        // EXP-1191: the shared round scroll-to-bottom button, centred 12dp
        // above the bar's rung (the list ends at the band's top edge, whose
        // top 8dp is the bar's own padding). The tap animates to the true
        // end, then re-pins follow-mode.
        JumpToBottomButton(
            visible = !follow && feed.isNotEmpty(),
            unseen = follower.unseen,
            onClick = {
                follower.jump()
                jumpScope.launch {
                    val last = listState.layoutInfo.totalItemsCount - 1
                    if (last >= 0) {
                        listState.animateScrollToItem(last)
                        listState.scrollBy(1_000_000f)
                    }
                    onFollowChange(true)
                }
            },
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(bottom = 4.dp),
        )
        // EXP-1162: the EXP-698 top fade is the header band's edge strip now
        // (`HeaderEdgeChrome`), over every face alike. EXP-1175: the list
        // starts below the status row (and the tabs), so its own head dissolves.
        run {
            // EXP-1256: the chat's edge in the page's own ground, no tint.
            EdgeFade(
                FadeEdge.Top,
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .height(DetailChrome.EDGE_TOP.dp),
                ground = true,
            )
        }
        }
    }
}

/** One session card in the transcript, the block gap above it. */
@Composable
internal fun SessionCardRow(row: SessionTree.SessionChatRow, render: @Composable (SessionTree.SessionChatRow) -> Unit) {
    TranscriptRow(TranscriptGap.Block) {
        Box(Modifier.testTag("session-tool-card")) { render(row) }
    }
}

/**
 * EXP-1175: everything a plan/question card needs, held once so the
 * transcript and the chat draw the SAME cards from the same inputs.
 */
private class AnswerCards(
    /** Lock keys of the steps whose answer is out (sent or acknowledged). */
    val answered: Set<String>,
    val activeQuestionIds: Set<Long>,
    val answerEnabled: Boolean,
    val answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    val answerLabels: Map<String, String>,
    val onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
    val onPlanFollowUp: (AgentFeedItem.Question, String, String) -> Unit,
    /** #NEW-146: the posted elicitation cards and how a card row draws. */
    val elicitationCards: ElicitationFeedCards = ElicitationFeedCards.None,
    val renderCard: @Composable (SessionTree.SessionChatRow) -> Unit = {},
)

/** EXP-1175: one card row — an ask's stepper or a single question/plan card;
 *  any other row draws nothing. */
@Composable
private fun AnswerCardRow(row: AgentFeedRow, cards: AnswerCards) {
    // S-3: the relay's ask lives inline only now (dock.json); the store
    // shot's pop-out (`4_steering`) finds it by this tag.
    Box(Modifier.testTag("feed-question")) { AnswerCardRowBody(row, cards) }
}

@Composable
private fun AnswerCardRowBody(row: AgentFeedRow, cards: AnswerCards) {
    // #NEW-146 (elicitation-card.json LIVE): a third-party MCP server's
    // elicitation draws THE posted card (its form or URL review, answered
    // via `sessions.answer`, the × = cancel), never the frame's bare options:
    // a lone question frame or a one-step ask.
    val lone = when (row) {
        is AgentFeedRow.QuestionStepper -> row.steps.singleOrNull()
        is AgentFeedRow.Single -> row.item as? AgentFeedItem.Question
        else -> null
    }
    val elicitation = lone?.let { cards.elicitationCards.rowFor(it.wireId, it.resolved) }
    if (elicitation != null) {
        cards.renderCard(elicitation)
        return
    }
    when (row) {
        is AgentFeedRow.QuestionStepper -> QuestionStepperCard(
            askId = row.askId,
            steps = row.steps,
            answered = cards.answered,
            activeQuestionIds = cards.activeQuestionIds,
            answerEnabled = cards.answerEnabled,
            answerStates = cards.answerStates,
            answerLabels = cards.answerLabels,
            onAnswer = cards.onAnswer,
        )
        is AgentFeedRow.Single -> {
            val item = row.item as? AgentFeedItem.Question ?: return
            QuestionCard(
                item = item,
                active = item.id in cards.activeQuestionIds,
                answerEnabled = cards.answerEnabled,
                state = cards.answerStates[item.wireId],
                stepLabel = null,
                onAnswer = { keys, text -> cards.onAnswer(item, keys, text) },
                onPlanFollowUp = { key, text -> cards.onPlanFollowUp(item, key, text) },
            )
        }
        else -> Unit
    }
}

/** Whether [row] is the docked card row (a stepper by its ask, a card by id). */
private fun isSameAskRow(row: AgentFeedRow, docked: AgentFeedRow): Boolean = when {
    row is AgentFeedRow.QuestionStepper && docked is AgentFeedRow.QuestionStepper -> row.askId == docked.askId
    row is AgentFeedRow.Single && docked is AgentFeedRow.Single -> row.item.id == docked.item.id
    else -> false
}

/** EXP-356: conversation tabs — Main plus one chip per RUNNING subagent
 *  (ended tabs are dropped, EXP-387), labeled with the run's DESCRIPTION when
 *  the spawning call gave one and its agent type otherwise (EXP-847), and a
 *  spinner while it works. */
@Composable
private fun AgentTabStrip(
    agents: List<AgentFeedRow.SubagentRun>,
    selected: String?,
    onSelect: (String?) -> Unit,
) {
    // EXP-927: the tabs read in the transcript's own column — they name the
    // conversations the rows below belong to, so they may not start anywhere
    // else (their horizontal inset is the face's, like every row's).
    ReadingColumn {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AgentTabChip(label = "Main", running = false, selected = selected == null) {
                onSelect(null)
            }
            agents.forEach { run ->
                AgentTabChip(
                    label = run.label,
                    running = !run.completed,
                    selected = selected == run.subagentId,
                ) {
                    onSelect(run.subagentId)
                }
            }
        }
    }
}

@Composable
private fun AgentTabChip(
    label: String,
    running: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
) {
    GlassPill(
        label,
        size = PillSize.Sm,
        mode = PillMode.Select,
        selected = selected,
        maxLines = 1,
        onClick = onClick,
        leading = if (running) {
            {
                InlineSpinner(
                    size = 10.dp,
                    strokeWidth = 1.5.dp,
                    color = LocalContentColor.current,
                )
            }
        } else {
            null
        },
    )
}

/**
 * #EXP-2067 / #EXP-2073 (chat-express.json DRAW): an agent's narration row:
 * a text without a block = THE bubble as before; with blocks = its segments,
 * each prose run THE bubble ([content] paints its markdown; `last` = the
 * row's last segment), each block THE surface card frames, ONE sender group:
 * name + tail on the first segment, the `HH:mm` on the last prose bubble.
 */
@Composable
internal fun ExpressNarration(
    item: AgentFeedItem.Narration,
    final: Boolean,
    author: String?,
    tail: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable (text: String, last: Boolean) -> Unit,
) {
    val sessionId = com.exponential.app.ui.chat.LocalExpressSession.current
    val segments = if (sessionId != null) {
        val key = com.exponential.app.ui.chat.feedExpressRowKey(sessionId.orEmpty(), item.messageId, item.seq ?: item.id)
        com.exponential.app.ui.chat.rememberExpressSegments(key, item.text, final)?.let { key to it }
    } else {
        null
    }
    if (segments == null) {
        MessageBubble(
            own = false,
            // #EXP-1864: its first fragment's time.
            time = item.at?.let(::feedClock),
            author = author,
            modifier = modifier,
            testTag = "session-agent-narration",
            tail = tail,
        ) { content(item.text, true) }
        return
    }
    val (key, list) = segments
    val lastIndex = list.lastIndex
    com.exponential.app.ui.chat.ExpressSegments(rowKey = key, segments = list, modifier = modifier) { text, first, lastProse ->
        MessageBubble(
            own = false,
            time = if (lastProse) item.at?.let(::feedClock) else null,
            author = if (first) author else null,
            testTag = "session-agent-narration",
            tail = first && tail,
        ) { content(text, lastProse && list.indexOfLast { it is com.exponential.app.domain.ChatExpress.RowSegment.Prose } == lastIndex) }
    }
}

/**
 * The trailing "agent is busy" row (EXP-389/EXP-850): the running agent's own
 * brand mark, pulsing, beside what the agent is doing —
 * `{verb}… ({duration} · ↓ {tokens} tokens)`, or the running workflow's
 * caption in place of the verb. The clock ticks here, once a second, so the
 * transcript around it is never recomposed for it.
 *
 * The PULSE is the mark alone (EXP-850 S5): the caption is text somebody is
 * reading and must not breathe under them. Reduced motion pins the mark at
 * full opacity.
 */
@Composable
internal fun WorkingIndicatorRow(
    modifier: Modifier = Modifier,
    startedAt: Long? = null,
    tokens: Long? = null,
    writing: WorkingWriting? = null,
    workflowCaption: String? = null,
    agent: String? = null,
) {
    // One tick a second, only while a start is known — with no clock to show
    // there is nothing to recompose for. EXP-1501: a streaming tool call runs
    // its own clock, with or without a turn start.
    val clockStart = writing?.startedAt ?: startedAt
    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(clockStart) {
        if (clockStart == null) return@LaunchedEffect
        while (true) {
            nowMs = System.currentTimeMillis()
            delay(WORKING_CLOCK_TICK_MS)
        }
    }
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // EXP-850: WHICH agent is working, not a generic assistant glyph.
        // EXP-1184: claude steps its own spark; any other agent pulses its
        // brand mark (the neutral `settings-agents` concept when unknown).
        AgentWorkingMark(
            agent,
            13.dp,
            fallbackTint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        Text(
            workingCaption(startedAt, tokens, nowMs, workflowCaption, writing),
            // #EXP-2630: one line with tabular figures, so the second tick
            // never flips the row between one and two lines (web/iOS/desktop).
            style = transcriptToolStyle().copy(fontFeatureSettings = "tnum"),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * The working mark's alpha (EXP-850 S5): 1 → 0.4 and back, [WORKING_PULSE_MS]
 * each way. Shared with the Work tabs' Run mark (EXP-1162), so the two beat
 * alike. Reduced motion pins it at 1.
 */
@Composable
internal fun rememberWorkingMarkPulse(): androidx.compose.runtime.State<Float> {
    val reduceMotion = LocalReduceMotion.current
    // A State, read in the draw phase (`graphicsLayer`): reading the value in
    // composition would recompose the caller on every animation frame.
    val pulse = rememberInfiniteTransition(label = "working").animateFloat(
        initialValue = 1f,
        targetValue = if (reduceMotion) 1f else 0.4f,
        animationSpec = infiniteRepeatable(
            tween(WORKING_PULSE_MS, easing = FastOutSlowInEasing),
            RepeatMode.Reverse,
        ),
        label = "workingAlpha",
    )
    return pulse
}

/** EXP-850 (S5): the working caption's clock tick, and the brand mark's
 *  pulse (1.4s each way, ease-in-out — the ×4 number). */
private const val WORKING_CLOCK_TICK_MS = 1_000L

private const val WORKING_PULSE_MS = 1_400
