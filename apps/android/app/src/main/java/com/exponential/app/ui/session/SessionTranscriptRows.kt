package com.exponential.app.ui.session

import com.exponential.app.ui.theme.ExpMono
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.layout
import com.exponential.app.ui.components.SkeletonRows
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.exponential.app.domain.OPEN_RESULTS_LABEL
import com.exponential.app.domain.SESSION_INLINE_TILE_HEIGHT
import com.exponential.app.domain.sessionResultPicture
import com.exponential.app.domain.SessionResultEntry
import com.exponential.app.domain.sessionResultTileCaption
import com.exponential.app.domain.sessionResultTileHeightFitting
import com.exponential.app.ui.work.ResultPreviewDialog
import com.exponential.app.ui.work.ResultTile
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.Trace as TraceModels
import com.exponential.app.domain.TraceStatus
import com.exponential.app.domain.TraceSpec
import com.exponential.app.domain.SUBAGENT_FALLBACK_TYPE
import com.exponential.app.domain.durationMs
import com.exponential.app.ui.components.CodeBlock
import com.exponential.app.ui.components.CodeBlockLanguage
import com.exponential.app.ui.components.Trace
import com.exponential.app.ui.components.TraceCollapsible
import com.exponential.app.ui.components.TraceLine
import com.exponential.app.ui.components.TraceSize
import com.exponential.app.ui.components.rememberTickingNow
import com.exponential.app.ui.components.traceTitleWithSubject
import com.exponential.app.domain.AgentFeedRow
import com.exponential.app.domain.ToolCallSummary
import com.exponential.app.domain.ExpToolDisplay
import com.exponential.app.domain.ExpToolGroup
import com.exponential.app.domain.ExpToolRow
import com.exponential.app.domain.ToolResultPreview
import com.exponential.app.domain.ToolGroupSummary
import com.exponential.app.domain.WorkCards
import com.exponential.app.domain.WorkflowState
import com.exponential.app.domain.caption
import com.exponential.app.domain.ScriptCards
import com.exponential.app.domain.foldedPhases
import com.exponential.app.domain.isScriptCall
import com.exponential.app.domain.laneAgent
import com.exponential.app.domain.scriptCardInput
import com.exponential.app.domain.workCard
import com.exponential.app.domain.COMPACTED_LABEL
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.SteerMessageSegment
import com.exponential.app.domain.imageMarker
import com.exponential.app.domain.parseSteerMessage
import com.exponential.app.domain.steerMessageSegments
import com.exponential.app.domain.SlashCommand
import com.exponential.app.domain.label
import com.exponential.app.domain.rowClass
import com.exponential.app.domain.transcriptGap
import com.exponential.app.ui.components.ExponentialMark
import com.exponential.app.ui.components.IssueChip
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.domain.TranscriptGrouping
import com.exponential.app.ui.chat.MessageBubble
import com.exponential.app.ui.chat.SenderAvatar
import com.exponential.app.ui.chat.TranscriptBubbleRow
import com.exponential.app.ui.chat.authorLine
import com.exponential.app.ui.chat.hasTail
import com.exponential.app.ui.chat.FeedMarkerRow
import com.exponential.app.ui.issue.NeedsInputAmber
import com.exponential.app.ui.markdown.IssueRefHandler
import com.exponential.app.ui.markdown.LocalIssueRefBare
import com.exponential.app.ui.markdown.LocalIssueRefs
import com.exponential.app.ui.markdown.LocalMentions
import com.exponential.app.ui.markdown.MentionResolver
import com.exponential.app.ui.markdown.annotate
import com.exponential.app.ui.markdown.LocalInlineCodeStyle
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassButton
import com.exponential.app.ui.theme.glassRow

/**
 * EXP-356: one row of the focused subagent's tab ([subagentLaneRows],
 * [laneTranscriptLayout]): the same gap ladder as the main feed (two bubbles
 * in a row take the group's gaps), the grouping's avatar and name, the row.
 * #EXP-2074: its narration takes THE main lane's Express path
 * ([ExpressNarration] under the feed's [com.exponential.app.ui.chat.LocalExpressSession]
 * / [com.exponential.app.ui.chat.LocalExpressActions]), FINAL by
 * [laneNarrationFinal].
 */
@Composable
internal fun SubagentLaneItem(
    laneRows: List<AgentFeedRow>,
    index: Int,
    laneLayouts: Map<Long, FeedRowLayout>,
    run: AgentFeedRow.SubagentRun,
    liveRowId: Long?,
    live: Boolean,
    working: Boolean,
) {
    val laneRow = laneRows[index]
    val laneLayout = laneLayouts[laneRow.id]
    val layout = laneLayout?.layout
    TranscriptRow(
        if (laneLayout?.groupGap == true) {
            layout?.gap?.dp ?: 0.dp
        } else {
            transcriptGap(laneRows.getOrNull(index - 1)?.rowClass, laneRow.rowClass).dp
        },
    ) {
        TranscriptBubbleRow(
            layout = layout?.copy(gap = 0),
            avatar = { layout?.sender?.let { SenderAvatar(it) } },
        ) {
            LaneRow(
                laneRow,
                liveItemId = liveRowId,
                live = live,
                author = layout.authorLine(),
                tail = layout.hasTail(),
                final = laneNarrationFinal(index, laneRows.size, working, run.completed),
            )
        }
    }
}

/**
 * EXP-856: a SECOND copy of an agent that is still running — messaging a live
 * agent resumes it from its transcript, and both copies then edit the same
 * files. The engine writes the sentence; every client renders it verbatim in
 * amber, and a workflow's own warnings stay under its card even when the card
 * is collapsed.
 */
@Composable
internal fun DuplicateAgentRow(item: AgentFeedItem.DuplicateAgent) {
    Row(
        modifier = Modifier.fillMaxWidth().testTag("duplicate-agent-row"),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            ExpIcons.uiWarning,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = NeedsInputAmber,
        )
        Text(
            item.detail,
            style = transcriptToolStyle(),
            color = NeedsInputAmber,
            modifier = Modifier.weight(1f),
        )
    }
}

/**
 * EXP-850 (S3) / EXP-1240: a claude `Workflow` call as THE Work card — drawn
 * IN PLACE OF the `Workflow` tool row with the same id: the phases as a
 * segment bar, the finished ones folded into one row, the running phase's
 * lanes one line each. A lane opens that agent's own tab (EXP-1225: a
 * workflow agent is a conversation tab like any subagent). EXP-856: the
 * duplicate warnings stay under the card whatever it is doing.
 */
@Composable
internal fun WorkflowWorkCard(
    workflow: WorkflowState,
    duplicates: List<AgentFeedItem.DuplicateAgent>,
    onOpenAgent: (subagentId: String) -> Unit,
) {
    val card = remember(workflow) { workflow.workCard() }
    val folded = remember(workflow, card) { workflow.foldedPhases(card) }
    // #EXP-2630 HOLD: the tallest rows this workflow drew while it runs, kept
    // per workflow id (0 = dropped once it settles), so the card never shrinks.
    val heldBox = remember(workflow.id) { intArrayOf(0) }
    val held = remember(heldBox, card) { WorkCards.hold(heldBox[0], card).also { heldBox[0] = it } }
    WorkCardView(
        card = card,
        foldedPhases = folded,
        hold = held,
        onOpenLane = { target -> workflow.laneAgent(target)?.agentId?.let(onOpenAgent) },
    ) {
        if (duplicates.isNotEmpty()) {
            Column(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                duplicates.forEach { DuplicateAgentRow(it) }
            }
        }
    }
}

/**
 * EXP-1240: a subagent's work as THE Work card — its name, the calls it made,
 * done or running. [onOpen] opens the subagent's own tab, where its rows live
 * (null = the card heading that tab). EXP-748: the count is the publisher's.
 */
@Composable
internal fun SubagentWorkCard(run: AgentFeedRow.SubagentRun, onOpen: (() -> Unit)?) {
    val card = remember(run.label, run.completed, run.toolCount) { run.workCard() }
    WorkCardView(card = card, onOpenSubagent = onOpen)
}

/** EXP-1259 D8.3: the transcript's first load — skeleton rows in its own
 *  column, the phase as a muted caption under them (web
 *  `transcript-placeholder`). */
@Composable
internal fun TranscriptPlaceholder(caption: String) {
    ReadingColumn {
        Column(
            modifier = Modifier.padding(vertical = 16.dp).testTag("transcript-placeholder"),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            SkeletonRows(rowHeight = 36.dp)
            Text(
                caption,
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** Fold threshold for user/question text — the initial prompt can be 16 KiB. */
private const val CLAMP_LINES = 6

/** EXP-698: the fold is ONE height on every card, not six lines of whatever
 *  text style happened to be in scope — web's `max-h-40`, iOS's `maxHeight:
 *  160`. Six body lines came out a different height per card and made the feed
 *  look ragged. */
private val FOLD_HEIGHT = 160.dp
private const val CLAMP_CHARS = 600

private fun clampable(text: String): Boolean =
    text.length > CLAMP_CHARS || text.count { it == '\n' } >= CLAMP_LINES

/** A card body's Show more / Show less text button. */
@Composable
private fun ShowMoreToggle(expanded: Boolean, onToggle: () -> Unit) {
    Text(
        if (expanded) "Show less" else "Show more",
        style = MaterialTheme.typography.labelSmall,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        modifier = Modifier
            .clickable(onClick = onToggle)
            .padding(top = 2.dp)
            .testTag("show-more-toggle"),
    )
}

/** Markdown body folded behind Show more (EXP-440): maxLines can't clamp a block
 *  Column, so the fold is a height clamp + clip at [FOLD_HEIGHT]; the fold
 *  decision stays the source-text heuristic. */
@Composable
internal fun FoldableMarkdown(
    text: String,
    expanded: Boolean,
    softBreaks: Boolean = false,
    onToggle: () -> Unit,
) {
    val folds = remember(text) { clampable(text) }
    // MarkdownView brings its own SelectionContainer (EXP-534, `selectable`).
    MarkdownView(
        text,
        modifier = if (folds && !expanded) {
            Modifier.foldedTo(FOLD_HEIGHT)
        } else {
            Modifier
        },
        softBreaksAsNewlines = softBreaks,
    )
    if (folds) {
        ShowMoreToggle(expanded, onToggle)
    }
}

/** The fold CLIPS naturally-laid-out content instead of constraining its
 *  measurement — iOS `.frame(maxHeight:).clipped()` / web `max-h-40
 *  overflow-hidden` parity. A max-height CONSTRAINT squeezes every block's
 *  measure pass, and an `aspectRatio` image whose width is pinned by
 *  `fillMaxWidth` degenerates under a too-small max height (EXP-605: prompt
 *  images collapsing onto the surrounding text). */
private fun Modifier.foldedTo(clampHeight: Dp): Modifier =
    clipToBounds().layout { measurable, constraints ->
        val placeable = measurable.measure(
            constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity),
        )
        val height = minOf(placeable.height, clampHeight.roundToPx())
        layout(placeable.width, height) { placeable.placeRelative(0, 0) }
    }

// A human turn (EXP-78): the initial prompt or a steered message — rendered
// end-aligned like the sender's own chat bubble, whole (#EXP-1888).
//
// EXP-698: a steered message WITH images (EXP-511) splits into its prose —
// whose `[Image #N]` references render as pills inline with the words — and
// the embeds, which sit below it.
@Composable
private fun UserMessageBubble(text: String, nested: Boolean = false, at: Long? = null, tail: Boolean = false) {
    // #EXP-1736: THE message bubble, the viewer's side; EXP-787: inside a
    // subagent group the turn keeps the group's own rhythm; #EXP-1864: its
    // relay stamp as the footer.
    MessageBubble(
        own = true,
        time = at?.let(::feedClock),
        modifier = if (nested) Modifier.padding(vertical = 5.dp) else Modifier,
        tail = tail,
    ) { UserMessageBody(text) }
}

/** A human turn's body inside its bubble: the prose (its `[Image #N]`
 *  markers as pills), the images, the file tiles. */
@Composable
internal fun UserMessageBody(text: String, highlight: at.exponential.ui.primitives.MarkdownHighlight? = null) {
    val parsed = remember(text) { parseSteerMessage(text) }
    val hasImages = parsed.attachmentIds.isNotEmpty()
    // Wave D: file lines peel off too — rendered as file tiles below.
    val hasFiles = parsed.files.isNotEmpty()
    val prose = if (hasImages || hasFiles) parsed.text else text
    Column {
        when {
            // Markers are only meaningful against embeds that exist —
            // an `[Image #2]` typed into an image-less message is
            // prose, and rendering it as a pill would promise a
            // preview there is nothing to preview.
            hasImages && parsed.markers.isNotEmpty() ->
                MarkerProse(parsed.text, count = parsed.attachmentIds.size)
            prose.isNotEmpty() ->
                MarkdownView(prose, softBreaksAsNewlines = true, highlight = highlight)
        }
    }
    if (hasImages) {
        MarkdownView(
            parsed.attachmentIds.joinToString("\n") {
                "![image](/api/attachments/$it)"
            },
            softBreaksAsNewlines = true,
        )
    }
    if (hasFiles) {
        SteerFileRows(parsed.files)
    }
}

/**
 * A user message's prose with its `[Image #N]` markers drawn as pills
 * (EXP-698). One FlowRow per LINE (so hard breaks survive), each contract
 * segment one child, so a pill wraps with the sentence around it instead of
 * forcing its own line.
 *
 * Text segments go through [annotate] with autolink on — the same linkifying
 * the feed gives every other message — but NOT through the block markdown
 * renderer: a document is a stack of blocks and blocks cannot flow around an
 * inline pill. Web's marker renderer makes the identical trade (it linkifies
 * the segments and no more), so `**bold**` stays literal in a message that
 * names its images, on both clients. A `#IDENT` here renders as its styled
 * span rather than a painted chip — the chip painter needs MarkdownView's own
 * per-line layout callback.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MarkerProse(text: String, count: Int) {
    val issueRefs = LocalIssueRefs.current
    val mentions = LocalMentions.current
    val inlineCode = LocalInlineCodeStyle.current
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        text.split("\n").forEach { line ->
            if (line.isBlank()) {
                Spacer(Modifier.height(4.dp))
                return@forEach
            }
            FlowRow(
                // NO horizontal gap: a segment carries its own spaces (the
                // composer always inserts a marker space-separated), so an
                // arrangement gap on top of them doubled the air around every
                // pill. Web renders the same split as one `pre-wrap` flow.
                horizontalArrangement = Arrangement.Start,
                verticalArrangement = Arrangement.spacedBy(2.dp),
                // TalkBack reads the line as ONE sentence; without the merge
                // it announces every segment and pill as a separate node.
                modifier = Modifier.semantics(mergeDescendants = true) {},
            ) {
                steerMessageSegments(line).forEach { segment ->
                    when (segment) {
                        // A marker outside 1..count — hand-typed, or left
                        // behind by an edit — is PROSE, not a pill.
                        is SteerMessageSegment.Marker ->
                            if (segment.index in 1L..count.toLong()) {
                                GlassPill(
                                    "Image ${segment.index}",
                                    size = PillSize.Sm,
                                    mode = PillMode.Readonly,
                                    icon = ExpIcons.editorImage,
                                    modifier = Modifier.align(Alignment.CenterVertically),
                                )
                            } else {
                                ProseText(
                                    imageMarker(segment.index),
                                    issueRefs,
                                    mentions,
                                    inlineCode,
                                )
                            }
                        is SteerMessageSegment.Text ->
                            ProseText(segment.text, issueRefs, mentions, inlineCode)
                    }
                }
            }
        }
    }
}

/** One text run of a [MarkerProse] line — a single [Text], linkified. */
@Composable
private fun FlowRowScope.ProseText(
    text: String,
    issueRefs: IssueRefHandler?,
    mentions: MentionResolver?,
    inlineCode: MdStyle.InlineCodeStyle,
) {
    if (text.isEmpty()) return
    val bare = LocalIssueRefBare.current
    Text(
        remember(text, issueRefs, mentions, inlineCode, bare) {
            annotate(
                text, emptyList(), issueRefs, mentions,
                autolink = true, inlineCode = inlineCode, bare = bare,
            )
        },
        style = LocalMarkdownBodyStyle.current,
        modifier = Modifier.align(Alignment.CenterVertically),
    )
}

// A permission prompt the agent hit (EXP-249) — the card itself has nothing to
// press (the desktop TUI owns the decision), but a reply typed below reaches
// the same prompt, so say so instead of dead-ending the viewer (EXP-529).
/**
 * A transient API error the agent hit mid-turn (`api_error`): a quiet inline
 * row — never the rate-limit banner, never a wall. The message is the CLI's
 * own words, shown as plain text (not markdown); [errorType] trails it dimmer.
 */
@Composable
internal fun ApiErrorRow(message: String, errorType: String?) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            ExpIcons.uiWarning,
            contentDescription = null,
            modifier = Modifier.padding(top = 2.dp).size(12.dp),
            tint = MaterialTheme.colorScheme.error.copy(alpha = 0.7f),
        )
        Text(
            message,
            style = MaterialTheme.typography.bodySmall,
            color = muted,
            modifier = Modifier.weight(1f),
        )
        if (!errorType.isNullOrBlank()) {
            Text(
                remember(errorType) { errorType.replace('_', ' ') },
                style = MaterialTheme.typography.labelSmall,
                color = muted.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(top = 1.dp),
            )
        }
    }
}

@Composable
internal fun PermissionRow(tool: String, detail: String?, showHint: Boolean) {
    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(
                ExpIcons.uiPrivate,
                contentDescription = null,
                modifier = Modifier.size(12.dp),
                tint = ConnectingYellow,
            )
            Text(
                "Permission · $tool",
                style = transcriptToolStyle(),
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (!detail.isNullOrBlank()) {
                Text(
                    remember(detail) { middleTruncate(detail) },
                    style = MaterialTheme.typography.labelSmall.copy(fontFamily = ExpMono),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
        }
        if (showHint) {
            Text(
                "Approve on the desktop, or reply below to continue.",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(start = 20.dp),
            )
        }
    }
}

/**
 * EXP-916: one row of a LANE's projection ([projectLaneRows]) — an
 * edited-files card, a run of our own MCP calls (EXP-948), or the single item's
 * own row. A lane holds no generic tool runs and no nested subagents, so those
 * never reach here.
 */
@Composable
private fun LaneRow(
    row: AgentFeedRow,
    liveItemId: Long?,
    live: Boolean,
    nested: Boolean = false,
    /** #EXP-1736: the bubble's name line ([laneTranscriptLayout]). */
    author: String? = null,
    /** #EXP-1876: the bubble's tail (a group's first message). */
    tail: Boolean = false,
    /** #EXP-2074: a narration's Express FINAL ([laneNarrationFinal]). */
    final: Boolean = !live,
) {
    when (row) {
        is AgentFeedRow.Edits -> EditedFilesCard(items = row.items, liveItemId = liveItemId)
        is AgentFeedRow.ExpRun -> ExpToolGroupRow(items = row.items, nested = nested)
        is AgentFeedRow.Single -> SubagentItemRow(row.item, live = live, nested = nested, author = author, tail = tail, final = final)
        else -> Unit
    }
}

// EXP-773: one row of a subagent's conversation — its prose, a turn addressed
// to it, or one of its tool calls. Anything else a group somehow collected
// renders nothing rather than breaking the feed. `live` = the RUN still
// lives: an ended session's open reasoning never shimmers (main-site rule).
@Composable
private fun SubagentItemRow(
    item: AgentFeedItem,
    live: Boolean,
    nested: Boolean = false,
    author: String? = null,
    tail: Boolean = false,
    /** #EXP-2074: the narration's Express FINAL ([laneNarrationFinal]). */
    final: Boolean = !live,
) {
    when (item) {
        is AgentFeedItem.Tool -> ToolRow(item, nested = nested)
        // #EXP-2074 (chat-express.json WHICH ROWS): a subagent's narration
        // is agent text: THE main lane's path (key `n:<session>:<messageId>`,
        // one sender group, presses through the feed's handler).
        is AgentFeedItem.Narration -> ExpressNarration(
            item,
            final = final,
            author = author,
            tail = tail,
            modifier = if (nested) Modifier.padding(vertical = 5.dp) else Modifier,
        ) { text, _ -> MarkdownView(text, softBreaksAsNewlines = true) }
        is AgentFeedItem.ApiError -> ApiErrorRow(item.message, item.errorType)
        is AgentFeedItem.UserMessage -> UserMessageBubble(item.text, nested = nested, at = item.at, tail = tail)
        is AgentFeedItem.Thought -> ThoughtRow(item, running = live && !item.ended)
        else -> Unit
    }
}

/**
 * One tool call. EXP-846: a call to one of OUR tools renders as itself
 * ([ExpToolCallRow]) — the Exponential mark, the caption in the tense the call
 * is in, and what came back; every other tool keeps the generic wrench row.
 */
@Composable
internal fun ToolRow(
    item: AgentFeedItem.Tool,
    nested: Boolean = false,
    /** EXP-895: this call is the ONE still running ([liveToolRowId]). The
     *  transcript runs inside the flow, so this row — and only this row — opens
     *  itself. */
    live: Boolean = false,
) {
    // #EXP-1864 (`notices`): `Ended turn quietly` is THE inline marker on its
    // own line, never a trace beside the avatar.
    val notice = remember(item.name) { TranscriptGrouping.traceNotice(item.name) }
    if (notice != null) {
        FeedMarkerRow(notice, testTag = "session-notice-marker")
        return
    }
    // EXP-1279: a code-mode call is its Script card, the calls it made
    // grouped by tool.
    if (item.isScriptCall) {
        val card = remember(item) { ScriptCards.of(item.scriptCardInput()) }
        ScriptCardView(
            card = card,
            running = !item.settled,
            failed = item.failed,
            source = item.script?.source,
            diff = item.diff,
            modifier = if (nested) Modifier.padding(vertical = 2.dp) else Modifier,
        )
        return
    }
    // EXP-1241: a SETTLED comment call is the comment itself, in the comment
    // look; running or failed it keeps its ordinary row.
    if (isCommentCallCard(item)) {
        Box(modifier = if (nested) Modifier.padding(vertical = 2.dp) else Modifier) { CommentCallRow(item) }
        return
    }
    val exp = remember(item.name, item.settled) {
        ExpToolDisplay.forName(item.name, item.settled)
    }
    if (exp != null) {
        ExpToolCallRow(item = item, display = exp, nested = nested, live = live)
        return
    }
    TraceToolRow(item = item, live = live)
}

/**
 * EXP-1324: one tool call as its Trace line (`Trace.tool`): the kind's icon,
 * "Running ./gradlew …" (shimmering) → "Ran ./gradlew …", rose when it
 * failed. A settled call that printed is COLLAPSIBLE and opens onto its
 * output in THE CodeBlock (`execute` = the `ansi` Terminal pattern, a failed
 * call the destructive block). A settled `execute` whose output parses as a
 * test run with failures IS the failed-tests line instead ("Failed: 1 of 12
 * tests in StartupBenchmark"), its content the output.
 *
 * EXP-1206: [live] — the ONE call still running ([liveToolRowId]) — is the
 * line ALONE: nothing streams under it, so the transcript never jumps; a
 * settled row's output stays folded until the reader's tap. A call that
 * never settled and is not live reads settled.
 */
@Composable
private fun TraceToolRow(item: AgentFeedItem.Tool, live: Boolean) {
    var open by remember { mutableStateOf(false) }
    val model = remember(item.toolKind, item.settled, item.output, item.name, item.detail, item.failed, live) {
        traceToolModel(item, live)
    }
    val output = item.output
    // #EDE-130: find in chat's marks on the title, and the output's hint.
    val find = LocalFindPaint.current
    val highlight = find?.highlightOf(item.id)
    val hint = find?.outputHint(item.id)
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-tool-line")) {
        if (output == null || live) {
            TraceLine(model, highlight = highlight)
        } else {
            TraceCollapsible(
                open = open,
                onOpenChange = { open = it },
                trigger = { isOpen, toggle ->
                    TraceLine(
                        model,
                        open = isOpen,
                        onClick = toggle,
                        onClickLabel = if (isOpen) "Hide the output" else "Show the output",
                        highlight = highlight,
                        hint = hint,
                    )
                },
            ) {
                CodeBlock(
                    code = output,
                    language = if (item.toolKind == "execute") CodeBlockLanguage.Ansi else CodeBlockLanguage.Plain,
                    destructive = item.failed || model.icon == TraceSpec.ICON_FAILED,
                    scrollToEnd = true,
                    modifier = Modifier.testTag("session-tool-output"),
                )
            }
        }
    }
}

/**
 * EXP-1324: the reasoning line — "Thinking" (shimmering) while the thought
 * is open, "Thought for 5s" once its `ended` landed (`Trace.reasoning`).
 * Never collapsible: no text rides the wire.
 */
@Composable
internal fun ThoughtRow(item: AgentFeedItem.Thought, running: Boolean) {
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-thought-line")) {
        TraceLine(TraceModels.reasoning(running, item.durationMs))
    }
}

/**
 * EXP-1324: a subagent as its Trace line — "Running the Explore agent"
 * (shimmering) → "Ran the Explore agent" with the duration as the outline
 * badge (`Trace.subagent`, ticking while it runs); the line opens the
 * subagent's own tab, where its rows live. The label is the agent's TYPE.
 */
@Composable
internal fun SubagentLineRow(run: AgentFeedRow.SubagentRun, live: Boolean, onOpen: () -> Unit) {
    val running = live && !run.completed
    val now = rememberTickingNow(running)
    val type = run.agentType.trim()
    val model = TraceModels.subagent(
        label = if (type == SUBAGENT_FALLBACK_TYPE) "" else type,
        running = running,
        failed = false,
        durationMs = if (run.completed || running) run.durationMs(now) else null,
    )
    Trace(size = TraceSize.Sm) {
        TraceLine(
            model,
            badge = true,
            chevron = true,
            onClick = onOpen,
            onClickLabel = run.label,
            modifier = Modifier.testTag("session-subagent-line"),
        )
    }
}

/**
 * EXP-846: one call to an EXPONENTIAL MCP tool. The product's own mark instead
 * of the generic wrench, the contract caption in the tense the call is in
 * ("Creating issue" → "Created issue"), the subject the call named, and — once
 * it settles — a small preview of the row it touched. Nothing is forced: a call
 * whose answer named nothing is the mark and the caption, which already says
 * more than `mcp__exponential__exponential_issues_create` ever did.
 *
 * A FAILED call keeps the generic failed styling (the rose caption): what it
 * was trying to do still reads, what came back is nothing to preview.
 */
@Composable
private fun ExpToolCallRow(
    item: AgentFeedItem.Tool,
    display: ExpToolRow,
    nested: Boolean,
    live: Boolean = false,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (nested) Modifier.padding(vertical = 2.dp) else Modifier),
    ) {
        // EXP-1324: our call is a Trace line too — the mark, the sentence,
        // the call's `detail` muted after it (#EXP-1756: whatever the
        // publisher put there, a `subjectKey`-less list's `Product Feedback ·
        // 2 new` too, as web, desktop and iOS draw it); rose when it failed,
        // shimmering while it runs.
        val subject = item.detail?.takeIf { it.isNotBlank() }
        Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-exp-tool-line")) {
            TraceLine(
                title = remember(display.caption, subject) {
                    traceTitleWithSubject(display.caption, subject?.let { middleTruncate(it, EXP_TOOL_SUBJECT_MAX) })
                },
                leading = { ExponentialMark(size = 14.dp) },
                status = when {
                    item.failed -> TraceStatus.Error
                    live && !item.settled -> TraceStatus.Running
                    else -> null
                },
            )
        }
        if (item.settled && !item.failed) {
            if (display.result == ExpToolDisplay.RESULT_RESULTS) {
                // EXP-933: the run published its report — one tap to the
                // Work screen's Results face, not a preview of it.
                val openResults = LocalOpenResults.current
                if (openResults != null) {
                    ExpToolPreviewRow(onClick = openResults) {
                        Icon(
                            ExpIcons.workResults,
                            contentDescription = null,
                            modifier = Modifier.size(12.dp),
                            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                        )
                        Text(
                            OPEN_RESULTS_LABEL,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurface,
                            maxLines = 1,
                        )
                    }
                }
            } else if (display.result == ExpToolDisplay.RESULT_PICTURE) {
                ExpToolPicture(attachmentId = item.preview?.id)
            } else {
                ExpToolPreview(display = display, preview = item.preview)
            }
        }
    }
}

/**
 * EXP-1172: the picture an `exponential_sessions_show` call filed — ONE tile
 * under the row, the run's synced results looked up by the call's answer id
 * (`preview.id`). The Results face's tile at the inline base height, fitted to
 * the column by the same one-factor rule; caption = the call's text, else the
 * label; a tap opens the same full-size viewer. Nothing until the picture
 * synced (an upload in flight) or once it was removed.
 */
@Composable
private fun ExpToolPicture(attachmentId: String?) {
    val results = LocalSessionResults.current
    val entry = remember(results, attachmentId) { sessionResultPicture(results, attachmentId) } ?: return
    InlineResultPicture(
        entry = entry,
        modifier = Modifier
            .padding(start = EXP_TOOL_PREVIEW_INSET, top = 6.dp)
            .testTag("exp-tool-picture"),
    )
}

/**
 * One published picture as the transcript's inline tile (EXP-1172) — fitted to
 * the width at the inline height, opening the full preview. Shared by a
 * settled `sessions_show` row and the chat's pictures (EXP-1175).
 */
@Composable
private fun InlineResultPicture(entry: SessionResultEntry, modifier: Modifier = Modifier) {
    var open by remember { mutableStateOf(false) }
    BoxWithConstraints(
        modifier = Modifier
            .fillMaxWidth()
            .then(modifier),
    ) {
        val available = maxWidth.value.toInt()
        val tileHeight = remember(entry, available) {
            sessionResultTileHeightFitting(listOf(entry), available, SESSION_INLINE_TILE_HEIGHT)
        }
        ResultTile(
            entry = entry,
            tileHeight = tileHeight,
            onOpen = { open = true },
            caption = sessionResultTileCaption(entry),
        )
    }
    if (open) ResultPreviewDialog(entry = entry, onDismiss = { open = false })
}

/** How much of a subject a row shows before it middle-truncates — a title is
 *  not a path, so it gets less room than a file does. */
private const val EXP_TOOL_SUBJECT_MAX = 48

/**
 * EXP-846: what came back, per the contract's result kind — the issue preview
 * an issue-ref pill opens, a PR's link, `N results` for a list, a name chip for
 * everything else that names a row, and nothing at all for `none`.
 */
@Composable
private fun ExpToolPreview(display: ExpToolRow, preview: ToolResultPreview?) {
    val result = preview ?: return
    // EXP-920: an answer that named its entities renders them as chips — one
    // per group, each opening a preview sheet. A pre-EXP-920 publisher sends
    // no refs and the single-subject rendering below stays exactly as it was.
    if (result.refs.isNotEmpty()) {
        EntityRefChips(
            refs = result.refs,
            modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp),
        )
        return
    }
    when (display.result) {
        ExpToolDisplay.RESULT_ISSUE -> ExpToolIssuePreview(result)
        ExpToolDisplay.RESULT_PR -> {
            val url = result.url?.takeIf { it.isNotBlank() } ?: return
            val uriHandler = LocalUriHandler.current
            ExpToolPreviewRow(onClick = { uriHandler.openUri(url) }) {
                Icon(
                    ExpIcons.prOpen,
                    contentDescription = null,
                    modifier = Modifier.size(12.dp),
                    tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                )
                Text(
                    remember(url) { middleTruncate(url, EXP_TOOL_SUBJECT_MAX) },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ExpToolDisplay.RESULT_LIST -> {
            val count = result.count ?: return
            Text(
                "$count " + if (count == 1) "result" else "results",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 2.dp),
            )
        }
        // A row that has a NAME: the session, board, action or comment the
        // call touched. Its identifier wins when it has one.
        ExpToolDisplay.RESULT_SESSION,
        ExpToolDisplay.RESULT_BOARD,
        ExpToolDisplay.RESULT_ACTION,
        ExpToolDisplay.RESULT_COMMENT,
        -> {
            val label = result.identifier?.takeIf { it.isNotBlank() }
                ?: result.title?.takeIf { it.isNotBlank() }
                ?: return
            ExpToolPreviewRow(onClick = null) {
                Text(
                    remember(label) { middleTruncate(label, EXP_TOOL_SUBJECT_MAX) },
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        // `results` renders its `Open Results` button in [ExpToolCallRow],
        // `picture` its tile (EXP-1172).
        ExpToolDisplay.RESULT_RESULTS, ExpToolDisplay.RESULT_PICTURE -> Unit
        // `none`, and any result kind a newer contract invents: the caption
        // already said what happened.
        else -> Unit
    }
}

/**
 * EXP-846: the issue a call answered with, as the SAME preview an issue-ref
 * pill opens — the synced row's status glyph, its identifier and title, tapping
 * through to the issue. A preview naming an issue this client has not synced
 * (another team's, a board in the trash) still renders what the answer said,
 * inert: the agent did the thing, and a blank row would deny it.
 */
@Composable
private fun ExpToolIssuePreview(preview: ToolResultPreview) {
    val identifier = preview.identifier?.takeIf { it.isNotBlank() }
    val target = identifier?.let { LocalIssueRefs.current?.resolve(it) }
    val title = target?.title?.takeIf { it.isNotBlank() }
        ?: preview.title?.takeIf { it.isNotBlank() }
    if (identifier == null && title == null) return
    val refs = LocalIssueRefs.current
    // EXP-885: the SHARED chip, so a tool result names an issue exactly like
    // the `#IDENTIFIER` chip in the line above it does — this used to be the
    // preview shell's glass row with its own glyph size and label rung.
    IssueChip(
        identifier = identifier.orEmpty(),
        title = title,
        status = target?.resolvedStatus,
        onClick = if (target != null && refs?.canOpen == true) {
            { refs.onOpen(target) }
        } else {
            null
        },
        modifier = Modifier.padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp),
    )
}

/** The shell every settled-call preview sits in: a glass row under the
 *  caption, inset past the mark, tappable only when it has somewhere to go. */
@Composable
private fun ExpToolPreviewRow(
    onClick: (() -> Unit)?,
    content: @Composable RowScope.() -> Unit,
) {
    Row(
        modifier = Modifier
            .padding(start = EXP_TOOL_PREVIEW_INSET, top = 4.dp)
            .glassRow()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        content = content,
    )
}

/** Aligned under the caption, past the mark (12dp) and its 8dp gap. */
private val EXP_TOOL_PREVIEW_INSET = 20.dp

/** The folded-open output's ceiling — the contract's number (web `max-h-72`). */
private val ToolDiffMaxHeight = DomainContract.diffUiInlineDiffMaxHeight.dp

// A run of ≥2 consecutive tool calls collapsed into one row (EXP-97),
// expandable to the individual rows. EXP-785: the caption says what happened
// ("Ran 4 commands · edited 2 files · 1 failed") — `ToolGroupSummary`, the
// derivation shared ×4 — instead of counting calls. While the run is the
// trailing row of a live session, the latest call stays visible under the
// caption so the viewer still sees live progress.
@Composable
internal fun ToolGroupRow(items: List<AgentFeedItem.Tool>, liveTail: Boolean) {
    var expanded by remember { mutableStateOf(false) }
    // #EDE-130: a stop inside the fold opens it (it stays open, like a tap).
    val findOpened = findGroupKey(items) in LocalFindOpenGroups.current
    LaunchedEffect(findOpened) { if (findOpened) expanded = true }
    val caption = remember(items) {
        ToolGroupSummary.summarize(
            items.map { ToolCallSummary(it.toolKind ?: "other", it.detail, it.failed) },
        )
    }
    // EXP-1324: the fold is a TraceCollapsible over the members' own lines;
    // while it is the live tail the caption shimmers and the latest call's
    // LINE stays under it while folded (EXP-1206: never its output).
    Trace(size = TraceSize.Sm, modifier = Modifier.testTag("session-tool-group")) {
        TraceCollapsible(
            open = expanded,
            onOpenChange = { expanded = it },
            trigger = { isOpen, toggle ->
                TraceLine(
                    title = caption,
                    icon = ExpIcons.traceTool,
                    status = if (liveTail) TraceStatus.Running else null,
                    open = isOpen,
                    onClick = toggle,
                )
            },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(TraceSize.Sm.geometry.lineGap.dp)) {
                items.forEach {
                    ToolRow(it, nested = true, live = liveTail && it.id == items.last().id)
                }
            }
        }
        if (!expanded && liveTail) {
            Box(modifier = Modifier.padding(start = TraceSize.Sm.geometry.contentInset.dp)) {
                ToolRow(items.last(), nested = true, live = true)
            }
        }
    }
}

/**
 * EXP-948: a run of consecutive calls to ONE of our own MCP tools, as ONE row.
 * The generic group's fold — chevron, caption, expands to the individual rows —
 * but under the Exponential mark the single call rows already wear, and
 * captioned from the contract ("Reading 3 issues" → "Read 3 issues", plus
 * ` · N failed`): our tools are the most meaningful rows a transcript has, and
 * a pile of them used to disappear inside "N other tools".
 */
@Composable
internal fun ExpToolGroupRow(items: List<AgentFeedItem.Tool>, nested: Boolean = false) {
    var expanded by remember { mutableStateOf(false) }
    val caption = remember(items) { ExpToolGroup.expToolGroupCaption(items) }
    Trace(
        size = TraceSize.Sm,
        modifier = Modifier
            .fillMaxWidth()
            .then(if (nested) Modifier.padding(vertical = 2.dp) else Modifier)
            .testTag("session-exp-tool-group"),
    ) {
        TraceCollapsible(
            open = expanded,
            onOpenChange = { expanded = it },
            trigger = { isOpen, toggle ->
                TraceLine(
                    title = caption,
                    leading = { ExponentialMark(size = 14.dp) },
                    open = isOpen,
                    onClick = toggle,
                )
            },
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(TraceSize.Sm.geometry.lineGap.dp)) {
                items.forEach { ToolRow(it, nested = true) }
            }
        }
        if (!expanded) {
            // EXP-1172: a picture never hides in a fold — a folded run of
            // `exponential_sessions_show` calls draws its calls' tiles in call
            // order under the caption (expanded, each row draws its own).
            items.forEach { item ->
                if (!item.settled || item.failed) return@forEach
                val display = ExpToolDisplay.forName(item.name, settled = true) ?: return@forEach
                if (display.result == ExpToolDisplay.RESULT_PICTURE) {
                    ExpToolPicture(attachmentId = item.preview?.id)
                }
            }
        }
    }
}

// Middle-truncate a tool detail (paths etc.) so head AND tail stay readable.
// (TextOverflow.MiddleEllipsis needs a newer Compose than the pinned BOM.)
private fun middleTruncate(s: String, max: Int = 72): String {
    if (s.length <= max) return s
    val head = max * 2 / 3
    val tail = max - head - 1
    return s.take(head) + "…" + s.takeLast(tail)
}

// ── Misc rows ────────────────────────────────────────────────────────────────

/** EXP-724: what a finished compaction leaves behind — a quiet centered
 *  divider, so "why did it forget what we discussed" has an answer later. */
@Composable
internal fun CompactionMarkerRow() {
    // #EXP-1772: THE inline marker ([FeedMarkerRow]), a system input's too.
    FeedMarkerRow(COMPACTED_LABEL, testTag = "session-compaction-marker")
}

/** EXP-724: a steered message that IS a catalog command — the pill says a
 *  command ran instead of pretending the human typed prose. */
@Composable
internal fun CommandRow(command: SlashCommand, text: String) {
    val args = text.trim().drop(1 + command.name.length).trim()
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.End,
    ) {
        Row(
            modifier = Modifier
                .glassButton(active = false)
                .padding(horizontal = 10.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Icon(
                ExpIcons.codingCommand,
                contentDescription = null,
                modifier = Modifier.size(12.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            )
            Text(
                "/${command.name}",
                style = MaterialTheme.typography.labelMedium,
                fontFamily = ExpMono,
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (args.isNotEmpty()) {
                Text(
                    args,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(
                        alpha = TextEmphasis.Secondary,
                    ),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
