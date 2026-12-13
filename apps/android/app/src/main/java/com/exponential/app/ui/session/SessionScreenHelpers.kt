package com.exponential.app.ui.session

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.key
import androidx.compose.ui.input.key.key
import androidx.compose.ui.layout.layout
import com.exponential.app.domain.isScriptCall
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.ui.components.Trace
import com.exponential.app.domain.AgentFeedRow
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.ExpToolDisplay
import com.exponential.app.domain.WorkingWriting
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.Chats
import com.exponential.app.domain.projectLaneRows
import com.exponential.app.domain.label
import com.exponential.app.domain.TranscriptGrouping

// ── Status captions (FEED-26; the host's title dot reads `sessionDotTone`) ──

/**
 * FEED-26: a live run whose feed has been silent this long stops reading as a
 * healthy "Live" — the caption counts the quiet minutes and the dot goes the
 * steady amber of "Needs your input". Byte-identical across the four clients.
 */
internal const val STALE_ACTIVITY_AFTER_MS = 10L * 60L * 1000L

/**
 * FEED-26: whole minutes of silence once a live run crosses
 * [STALE_ACTIVITY_AFTER_MS] — null while it still reads as healthy (and
 * whenever nothing has dated the feed yet). [lastActivityMs] is OUR
 * observation of the last feed change, never a wire `at` (they are optional).
 */
internal fun staleActivityMinutes(lastActivityMs: Long?, nowMs: Long): Int? {
    val quiet = nowMs - (lastActivityMs ?: return null)
    if (quiet < STALE_ACTIVITY_AFTER_MS) return null
    return (quiet / 60_000L).toInt()
}

/** `Live · macbook` / `Needs your input · macbook` / `No activity for 27 min ·
 *  macbook` / `Session ended` — the caption under the identity line (S-3: no
 *  Paused). */
internal fun sessionStatusLine(
    phase: AgentPhase,
    deviceLabel: String?,
    awaiting: Boolean,
    /** FEED-26: minutes of silence, already thresholded (see
     *  [staleActivityMinutes]); null = the run reads as healthy. Awaiting
     *  and compacting runs never get one. */
    staleMinutes: Int? = null,
): String {
    val label = deviceLabel?.takeIf { it.isNotBlank() }
    return when (phase) {
        AgentPhase.Live -> {
            val prefix = when {
                awaiting -> "Needs your input"
                staleMinutes != null -> "No activity for $staleMinutes min"
                else -> "Live"
            }
            if (label != null) "$prefix · $label" else prefix
        }
        AgentPhase.Connecting, AgentPhase.Starting, AgentPhase.Idle -> "Connecting…"
        is AgentPhase.Ended -> "Session ended"
        is AgentPhase.Closed -> if (phase.reconnecting) "Reconnecting…" else "Disconnected"
    }
}

/** #EXP-1736 (transcript-grouping.json): who the raw feed's senders are:
 *  this session (its title, its agent), who started it (the S-3 origin, from
 *  the synced rows) and how a cross-session bubble opens its session (null =
 *  inert). */
internal data class FeedSenders(
    val chat: TranscriptGrouping.Chat,
    val origin: SessionTree.SessionXref?,
    val onOpen: ((sessionId: String) -> Unit)?,
    /** #EXP-1990 (MEMBER INPUTS): the viewer, and the team's members by id:
     *  a member's line in a team agent's group chat is theirs. */
    val viewerId: String? = null,
    val members: Map<String, com.exponential.app.data.db.UserEntity> = emptyMap(),
) {
    /** The member a row's sender is (their avatar); null = not a member. */
    fun memberOf(sender: TranscriptGrouping.Sender): com.exponential.app.data.db.UserEntity? =
        if (sender.kind == TranscriptGrouping.SenderKind.Member) members[sender.id] else null
}

/** #EXP-1943: the tree's call sessions a feed draws as cards; [onOpen]
 *  opens one (its call view), null = inert. */
internal class FeedCalls(val sessions: List<SessionTree.Session>, val onOpen: ((sessionId: String) -> Unit)?) {
    val ids: Set<String> = sessions.mapTo(HashSet()) { it.id }

    companion object {
        val None = FeedCalls(emptyList(), null)
    }
}

/** #EXP-1943 (session-card.json THE LIVE CHAT): the feed's call report
 *  relays ([SessionTree.feedCallSession]): [first] = the row drawing each
 *  call's card (its FIRST report), [hidden] = every later report,
 *  [summaries] = each call's newest report body, [reported] = the calls
 *  with a report in the feed. */
internal data class FeedCallFold(
    val first: Map<Long, String>,
    val hidden: Set<Long>,
    val summaries: Map<String, String>,
) {
    val reported: Set<String> get() = summaries.keys + first.values
}

internal fun feedCallFold(feed: List<AgentFeedItem>, callIds: Set<String>): FeedCallFold {
    if (callIds.isEmpty()) return FeedCallFold(emptyMap(), emptySet(), emptyMap())
    val first = LinkedHashMap<Long, String>()
    val hidden = HashSet<Long>()
    val summaries = HashMap<String, String>()
    val seen = HashSet<String>()
    for (item in feed) {
        val text = (item as? AgentFeedItem.UserMessage)?.text ?: continue
        val callId = SessionTree.feedCallSession(text, callIds) ?: continue
        if (seen.add(callId)) first[item.id] = callId else hidden += item.id
        val body = TranscriptGrouping.crossSessionInput(text)?.body?.trim().orEmpty()
        if (body.isNotEmpty()) summaries[callId] = body
    }
    return FeedCallFold(first, hidden, summaries)
}

/** A main-stream row's layout; [groupGap] = it and the row above it are
 *  both bubbles (the group's gaps replace the EXP-787 ladder there). */
internal data class FeedRowLayout(val layout: TranscriptGrouping.RowLayout, val groupGap: Boolean)

/** steer-enet.json REPLAY TAIL: the reader is within one viewport of the
 *  transcript's top: fewer items above the first visible one than the
 *  viewport shows, after scrolling up. */
internal fun nearTranscriptTop(firstVisibleIndex: Int, visibleCount: Int, scrolledUp: Boolean): Boolean =
    scrolledUp && visibleCount > 0 && firstVisibleIndex < visibleCount

/** The main feed's drawn rows; [checkIns] = a quiet tick line's ticks by row
 *  id, each tick's `at` oldest first (#EXP-1873 + #FEED-317: THE tool-group
 *  line covering that many ticks). */
internal data class ShownFeedRows(val rows: List<AgentFeedRow>, val checkIns: Map<Long, List<Long?>> = emptyMap())

/**
 * #EXP-1772 (transcript-grouping.json `markersShown`): the main feed's rows
 * without the markers nobody answered (a system input shows only when an
 * agent reply follows it before the next input or marker) and without the
 * blank agent turns, BEFORE the transcript layout (a hidden marker never
 * breaks a group). #EXP-1873 + #FEED-317 (`feedRows`): a quiet tick (a
 * schedule firing whose turn called quiet and said nothing visible: its work
 * folds in) is ONE line, consecutive ones collapse onto the last.
 */
internal fun dropHiddenFeedRows(rows: List<AgentFeedRow>, workflowIds: Set<String> = emptySet()): ShownFeedRows {
    val kinds = rows.map { row ->
        // #FEED-317: the agent's work (a tool line or run, an Exponential
        // tool run, a thought, a subagent line) folds into a quiet tick.
        when (row) {
            is AgentFeedRow.ToolRun, is AgentFeedRow.ExpRun, is AgentFeedRow.SubagentRun ->
                return@map TranscriptGrouping.FeedRowRole.Work
            else -> Unit
        }
        when (val item = (row as? AgentFeedRow.Single)?.item) {
            is AgentFeedItem.UserMessage -> when (val input = TranscriptGrouping.feedInput(item.text)) {
                is TranscriptGrouping.FeedInput.Marker ->
                    if (input.key == "schedule") TranscriptGrouping.FeedRowRole.Schedule else TranscriptGrouping.FeedRowRole.Marker
                // #FEED-254: another session's relayed line with a blank body draws nothing.
                is TranscriptGrouping.FeedInput.Relay ->
                    if (TranscriptGrouping.isBlankText(input.body)) TranscriptGrouping.FeedRowRole.Blank else TranscriptGrouping.FeedRowRole.Input
                // #EXP-1990: so does a member's line with a blank body.
                is TranscriptGrouping.FeedInput.Member ->
                    if (TranscriptGrouping.isBlankText(input.body)) TranscriptGrouping.FeedRowRole.Blank else TranscriptGrouping.FeedRowRole.Input
                else -> TranscriptGrouping.FeedRowRole.Input
            }
            is AgentFeedItem.Narration ->
                if (!TranscriptGrouping.isBlankText(item.text)) TranscriptGrouping.FeedRowRole.Reply else TranscriptGrouping.FeedRowRole.Blank
            is AgentFeedItem.Tool -> when {
                TranscriptGrouping.traceNotice(item.name) != null -> TranscriptGrouping.FeedRowRole.Quiet
                // A card stays drawn: a Workflow call, an edit's patch, a `show` call.
                item.callId?.let { it in workflowIds } == true || (!item.diff.isNullOrEmpty() && !item.isScriptCall) ||
                    ExpToolDisplay.row(item.name) == com.exponential.app.domain.AskDock.SHOW_CARD_CALL -> TranscriptGrouping.FeedRowRole.Other
                else -> TranscriptGrouping.FeedRowRole.Work
            }
            is AgentFeedItem.Thought, is AgentFeedItem.Subagent -> TranscriptGrouping.FeedRowRole.Work
            else -> TranscriptGrouping.FeedRowRole.Other
        }
    }
    if (kinds.none { it == TranscriptGrouping.FeedRowRole.Schedule || it == TranscriptGrouping.FeedRowRole.Marker || it == TranscriptGrouping.FeedRowRole.Blank }) {
        return ShownFeedRows(rows)
    }
    val shown = TranscriptGrouping.feedRows(kinds)
    val checkIns = HashMap<Long, List<Long?>>()
    val kept = rows.filterIndexed { index, row ->
        when (val drawn = shown[index]) {
            TranscriptGrouping.FeedRowShown.Hidden -> false
            TranscriptGrouping.FeedRowShown.Row -> true
            is TranscriptGrouping.FeedRowShown.CheckIn -> {
                // The schedule UserMessages are the ticks: keep each one's `at`.
                checkIns[row.id] = TranscriptGrouping.checkInTicks(kinds, index, drawn.count).map { tick ->
                    ((rows[tick] as? AgentFeedRow.Single)?.item as? AgentFeedItem.UserMessage)?.at
                }
                true
            }
        }
    }
    return ShownFeedRows(kept, checkIns)
}

/** The raw feed's viewer: every typed prompt there is the viewer's own
 *  turn (web `FEED_VIEWER`). */
internal const val FEED_VIEWER = "feed-viewer"

/**
 * #EXP-1736: the raw feed's rows as transcript items: narration = the
 * agent's message, a prompt = the viewer's own unless it parses as another
 * session's input ([TranscriptGrouping.crossSessionInput]: that session's
 * message; with [fromStart] the first one is the origin's: the fixture's
 * ONE origin rule over [FeedSenders.origin]), thoughts / tool calls /
 * edits / subagent lines = the agent's trace, every other row and every
 * session card = full.
 */
internal fun feedTranscriptLayout(
    rows: List<AgentFeedRow>,
    cards: SessionCardSlots,
    senders: FeedSenders,
    agent: String?,
    /** The rows begin at the feed's very first item (nothing earlier to load). */
    fromStart: Boolean,
    /** EXP-850 (S3): a `Workflow` call draws as its card (a full row). */
    workflowIds: Set<String> = emptySet(),
    /** #EXP-1943: the rows drawn as a call's card (full rows). */
    callRows: Set<Long> = emptySet(),
    /** #FEED-317: the quiet ticks' lines (the chat's own agent's trace). */
    checkInRows: Set<Long> = emptySet(),
): Map<Long, FeedRowLayout> {
    val sessions = LinkedHashMap<String, TranscriptGrouping.SessionRef>()
    senders.origin?.let { sessions[it.sessionId] = TranscriptGrouping.SessionRef(it.sessionId, it.name, it.agentId) }
    val members = LinkedHashMap<String, String>()
    val items = ArrayList<TranscriptGrouping.Item>()
    val bubbleIds = HashSet<String>()
    cards.head.forEach { items += TranscriptGrouping.Item("card:${it.id}", TranscriptGrouping.ItemKind.Full) }
    for (row in rows) {
        val id = "row:${row.id}"
        val item = when (row) {
            is AgentFeedRow.ToolRun, is AgentFeedRow.Edits, is AgentFeedRow.ExpRun, is AgentFeedRow.SubagentRun ->
                TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
            is AgentFeedRow.QuestionStepper -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            is AgentFeedRow.Single -> when (val feedItem = row.item) {
                is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(feedItem.text)) {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "agent")
                } else {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                }
                // #FEED-317: a quiet tick line = the agent's trace, beside its avatar.
                is AgentFeedItem.UserMessage -> if (row.id in checkInRows) {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                } else if (
                    row.id in callRows ||
                    Chats.commandDivider(feedItem.text) != null || SlashCommands.commandFor(feedItem.text, agent) != null
                ) {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                } else if (TranscriptGrouping.feedInput(feedItem.text) is TranscriptGrouping.FeedInput.Marker ||
                    // #EXP-2075: a teammate's press too (member-worded): a bodiless one is THE marker.
                    com.exponential.app.domain.ChatExpress.parseActionInput(
                        TranscriptGrouping.memberInputOf(feedItem.text)?.body ?: feedItem.text,
                    )?.body?.isBlank() == true
                ) {
                    // #EXP-1772: a system input is THE marker (full, never grouped).
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                } else {
                    bubbleIds += id
                    val input = TranscriptGrouping.feedInput(feedItem.text)
                    val cross = input as? TranscriptGrouping.FeedInput.Relay
                    if (cross != null) {
                        sessions.getOrPut(cross.sessionId) {
                            TranscriptGrouping.SessionRef(cross.sessionId, cross.name, null)
                        }
                    }
                    // #EXP-1990: a member's line in a team agent's group
                    // chat: theirs (the viewer's own = their own bubble).
                    val member = (input as? TranscriptGrouping.FeedInput.Member)?.takeIf { it.userId != senders.viewerId }
                    if (member != null) {
                        members.getOrPut(member.userId) { senders.members[member.userId]?.name?.takeIf { it.isNotBlank() } ?: member.name }
                    }
                    TranscriptGrouping.Item(
                        id,
                        TranscriptGrouping.ItemKind.Message,
                        authorKind = "user",
                        authorId = member?.userId ?: FEED_VIEWER,
                        authorSessionId = cross?.sessionId,
                    )
                }
                // #EXP-1864: a notice (`Ended turn quietly`) is THE marker:
                // full, never beside the avatar.
                is AgentFeedItem.Tool -> TranscriptGrouping.Item(
                    id,
                    if (feedItem.callId?.let { it in workflowIds } == true || TranscriptGrouping.traceNotice(feedItem.name) != null) {
                        TranscriptGrouping.ItemKind.Full
                    } else {
                        TranscriptGrouping.ItemKind.Trace
                    },
                )
                is AgentFeedItem.Thought -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                is AgentFeedItem.Subagent -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            }
        }
        items += item
        cards.after(row).forEach { items += TranscriptGrouping.Item("card:${row.id}:${it.id}", TranscriptGrouping.ItemKind.Full) }
    }
    val layouts = TranscriptGrouping.transcriptLayout(
        TranscriptGrouping.Input(
            viewerId = FEED_VIEWER,
            chat = senders.chat.copy(originSessionId = senders.origin?.sessionId, fromStart = fromStart),
            members = members.map { TranscriptGrouping.Named(it.key, it.value) },
            sessions = sessions.values.toList(),
            items = items,
        ),
    )
    val out = HashMap<Long, FeedRowLayout>(rows.size)
    var prev: String? = null
    val byRow = rows.associateBy { "row:${it.id}" }
    for (layout in layouts) {
        val row = byRow[layout.id]
        if (row != null) {
            out[row.id] = FeedRowLayout(layout, groupGap = layout.id in bubbleIds && prev != null && prev in bubbleIds)
        }
        prev = layout.id
    }
    return out
}

/**
 * EXP-916: a subagent lane's own projection: its consecutive edits fold into
 * ONE edited-files card, exactly as they do in the main transcript.
 * #FEED-256: a blank narration (a lone U+200B) draws no bubble.
 */
internal fun subagentLaneRows(run: AgentFeedRow.SubagentRun, workflowIds: Set<String>): List<AgentFeedRow> =
    projectLaneRows(
        run.items.filter { it !is AgentFeedItem.Narration || !TranscriptGrouping.isBlankText(it.text) },
        workflowIds,
    )

/**
 * #EXP-2074 (chat-express.json STREAMING): a lane narration row is FINAL by
 * the main lane's rule, per lane: another row of its OWN lane follows it
 * ([index] < [count] - 1), or its turn ended (the session not [working]) or
 * the subagent is [done]. (The old `!live` held every row of a live
 * transcript's lane open forever: an unclosed block never read `Unclosed`,
 * a trailing `<a2ui` prefix line stayed hidden.)
 */
internal fun laneNarrationFinal(index: Int, count: Int, working: Boolean, done: Boolean): Boolean =
    index < count - 1 || !working || done

/**
 * #EXP-1736: a subagent's own tab as transcript items, the subagent as the
 * chat's own sender (its label, the session avatar): its prose = its
 * bubbles, the turns addressed to it = the viewer's own, its calls and
 * thoughts its trace, anything else full. No origin: the tab is no
 * conversation another session started.
 */
internal fun laneTranscriptLayout(
    rows: List<AgentFeedRow>,
    run: AgentFeedRow.SubagentRun,
): Map<Long, FeedRowLayout> {
    val bubbleIds = HashSet<String>()
    val items = rows.map { row ->
        val id = "row:${row.id}"
        when (row) {
            is AgentFeedRow.Edits, is AgentFeedRow.ExpRun, is AgentFeedRow.ToolRun ->
                TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
            is AgentFeedRow.Single -> when (val feedItem = row.item) {
                is AgentFeedItem.Narration -> if (!TranscriptGrouping.isBlankText(feedItem.text)) {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "agent")
                } else {
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
                }
                is AgentFeedItem.UserMessage -> {
                    bubbleIds += id
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Message, authorKind = "user", authorId = FEED_VIEWER)
                }
                // #EXP-1864: a notice is THE marker (full, never grouped).
                is AgentFeedItem.Tool -> TranscriptGrouping.Item(
                    id,
                    if (TranscriptGrouping.traceNotice(feedItem.name) != null) TranscriptGrouping.ItemKind.Full else TranscriptGrouping.ItemKind.Trace,
                )
                is AgentFeedItem.Thought ->
                    TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Trace)
                else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
            }
            else -> TranscriptGrouping.Item(id, TranscriptGrouping.ItemKind.Full)
        }
    }
    val layouts = TranscriptGrouping.transcriptLayout(
        TranscriptGrouping.Input(
            viewerId = FEED_VIEWER,
            chat = TranscriptGrouping.Chat(
                sessionId = "subagent:${run.subagentId}",
                title = run.label,
                agentId = null,
                originSessionId = null,
            ),
            items = items,
        ),
    )
    val out = HashMap<Long, FeedRowLayout>(rows.size)
    var prev: String? = null
    val byRow = rows.associateBy { "row:${it.id}" }
    for (layout in layouts) {
        val row = byRow[layout.id]
        if (row != null) {
            out[row.id] = FeedRowLayout(layout, groupGap = layout.id in bubbleIds && prev != null && prev in bubbleIds)
        }
        prev = layout.id
    }
    return out
}

/** EXP-1398: where the session's own cards draw in its transcript
 *  ([AskDock.anchorSessionCards]) and the rows they draw as. */
internal class SessionCardSlots(
    private val anchors: AskDock.Anchors,
    private val rows: Map<String, SessionTree.SessionChatRow>,
) {
    /** The cards with no call in the feed, at the transcript's head. */
    val head: List<SessionTree.SessionChatRow> get() = anchors.unanchored.mapNotNull(rows::get)

    /** #EXP-2087: the WAITING cards with no call in the feed, after the
     *  transcript's last row. */
    val tail: List<SessionTree.SessionChatRow> get() = anchors.tail.mapNotNull(rows::get)

    /** The cards a feed row's calls posted, oldest first. */
    fun after(row: AgentFeedRow): List<SessionTree.SessionChatRow> {
        if (anchors.after.isEmpty()) return emptyList()
        val ids = when (row) {
            is AgentFeedRow.Single -> listOf(row.item.id)
            is AgentFeedRow.ToolRun -> row.items.map { it.id }
            is AgentFeedRow.Edits -> row.items.map { it.id }
            is AgentFeedRow.ExpRun -> row.items.map { it.id }
            else -> emptyList()
        }
        return ids.flatMap { anchors.after[it].orEmpty() }.mapNotNull(rows::get)
    }

    companion object {
        val None = SessionCardSlots(AskDock.Anchors(emptyMap(), emptyList()), emptyMap())
    }
}

/** #NEW-146 (elicitation-card.json LIVE): this session's engine-posted
 *  elicitation cards (opened) and their rows by message id. */
data class ElicitationFeedCards(
    val messages: List<SessionTree.Message>,
    val rows: Map<String, SessionTree.SessionChatRow>,
) {
    /** THE card a question frame draws as ([ElicitationCard.feedCard]);
     *  null = the frame stays. */
    fun rowFor(questionId: String, resolved: Boolean): SessionTree.SessionChatRow? {
        if (messages.isEmpty()) return null
        return com.exponential.app.domain.ElicitationCard.feedCard(messages, questionId, resolved)?.let(rows::get)
    }

    companion object {
        val None = ElicitationFeedCards(emptyList(), emptyMap())
    }
}

/** #EXP-2741 (transcript-grouping.json ASK INPUTS): the viewed session's
 *  `ask` mirrors of the relayed children and the question / plan rows of the
 *  origins they name (synced ones only), by origin message id. */
data class FeedAskOrigins(
    val mirrors: List<TranscriptGrouping.AskMirror>,
    val rows: Map<String, SessionTree.SessionChatRow>,
    /** Origin message id → the session it lives in. */
    val sessions: Map<String, String>,
) {
    /** THE origin card a relay of a forwarded ask draws in place of its
     *  bubble: synced, the relay's child's own, a question or plan; else null. */
    fun cardFor(relay: TranscriptGrouping.FeedInput.Relay): SessionTree.SessionChatRow? {
        if (rows.isEmpty()) return null
        val origin = TranscriptGrouping.askOrigin(relay.sessionId, relay.body, mirrors) ?: return null
        if (sessions[origin] != relay.sessionId) return null
        return rows[origin]
    }

    companion object {
        val None = FeedAskOrigins(emptyList(), emptyMap(), emptyMap())

        fun of(mirrors: List<TranscriptGrouping.AskMirror>, origins: List<SessionTree.Message>): FeedAskOrigins {
            val asks = origins.filter {
                val kind = (it.card?.get("kind") as? kotlinx.serialization.json.JsonPrimitive)?.content
                it.locked == null &&
                    (kind == com.exponential.app.domain.DomainContract.messageCardKindQuestion ||
                        kind == com.exponential.app.domain.DomainContract.messageCardKindPlan)
            }
            return FeedAskOrigins(
                mirrors,
                asks.mapNotNull { m -> SessionTree.askRow(m)?.let { m.id to it } }.toMap(),
                asks.associate { it.id to it.sessionId },
            )
        }
    }

}

/** #EXP-2741: the sessions whose forwarded asks [feed] relays (not reports,
 *  a body `askInput` reads), sorted. */
internal fun relayAskSessions(feed: List<AgentFeedItem>): List<String> {
    val out = sortedSetOf<String>()
    for (item in feed) {
        val text = (item as? AgentFeedItem.UserMessage)?.text ?: continue
        if (!text.startsWith("Message from ")) continue
        val relay = TranscriptGrouping.feedInput(text) as? TranscriptGrouping.FeedInput.Relay ?: continue
        if (!relay.report && TranscriptGrouping.askInput(relay.body) != null) out.add(relay.sessionId)
    }
    return out.toList()
}

/** Visually-at-the-bottom, with slack: the last item's bottom edge sits within
 *  [slackPx] of the viewport end (an empty list counts as bottom). A last item
 *  taller than the slack correctly reads as NOT near while its tail is off
 *  screen. */


internal fun LazyListState.isNearBottom(slackPx: Float): Boolean =
    // #EXP-1383: measured from the CONTENT's end — the bottom content
    // padding is not slack (#EXP-2520: [bottomDistance], THE follow input).
    bottomDistance() <= slackPx

private val FEED_CLOCK_FORMAT: java.time.format.DateTimeFormatter =
    java.time.format.DateTimeFormatter.ofPattern("HH:mm")

/** EXP-1521: the working row's caption inputs off the `turn` slot. */
internal data class WorkingTurn(val startedAt: Long?, val tokens: Long?, val writing: WorkingWriting?)

/** A relay stamp (epoch ms) as the local `HH:mm` a bubble / divider shows. */
internal fun feedClock(at: Long): String =
    java.time.Instant.ofEpochMilli(at).atZone(java.time.ZoneId.systemDefault()).format(FEED_CLOCK_FORMAT)

/**
 * EXP-784/818: the rate-limit banner's two strings, web `rateLimitBanner`: the
 * agent's own message (trimmed, else `Rate limit reached`) and, when it named
 * a reset, the RELATIVE countdown (`resets in 2h 57m`, the usage cards'
 * wording) shown as a separate muted caption, never joined. Mirrored ×4.
 */
internal data class RateLimitCaption(val message: String, val countdown: String?) {
    /** The banner's accessibility label: `"<message> <countdown>"`. */
    val accessibilityLabel: String
        get() = if (countdown == null) message else "$message $countdown"

    /**
     * FEED-61: the muted caption: the countdown when a reset is known, then
     * the wall's scope, `resets in 2h 10m · per account`, or the bare note
     * (web `rateLimitDetail`).
     */
    val detail: String
        get() = if (countdown == null) RATE_LIMIT_ACCOUNT_NOTE else "$countdown · $RATE_LIMIT_ACCOUNT_NOTE"
}

/**
 * FEED-61: what a wall is scoped to. A usage window belongs to the ACCOUNT,
 * so a model switch never lifts it; another account does (the pill beside
 * it). Byte-identical ×4 (web `RATE_LIMIT_ACCOUNT_NOTE`).
 */
internal const val RATE_LIMIT_ACCOUNT_NOTE = "per account"

internal fun rateLimitCaption(message: String?, resetsAtMs: Long?, nowMs: Long): RateLimitCaption {
    val head = message?.trim()?.takeIf { it.isNotEmpty() } ?: "Rate limit reached"
    val countdown = resetsAtMs?.takeIf { it > 0 }?.let {
        AgentUsagePresentation.resetCountdownAt(it, nowMs)
    }
    return RateLimitCaption(head, countdown)
}
