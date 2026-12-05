package com.exponential.app.ui.session

import com.exponential.app.ui.theme.ExpMono
import androidx.compose.foundation.shape.CircleShape
import com.exponential.app.ui.components.ExpCheckbox
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.key
import com.exponential.app.ui.components.InlineSpinner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.layout.PaddingValues
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.AgentFeedItem
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.QuestionOption
import com.exponential.app.domain.activeQuestionIds
import com.exponential.app.domain.askComplete
import com.exponential.app.domain.BACK_TO_CURRENT_STEP_LABEL
import com.exponential.app.domain.FREE_TEXT_ANSWER_PLACEHOLDER
import com.exponential.app.domain.PLAN_FEEDBACK_PLACEHOLDER
import com.exponential.app.domain.currentStepperStep
import com.exponential.app.domain.label
import com.exponential.app.domain.locksCard
import com.exponential.app.ui.components.ComposerSubmitButton
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.GlassTextField
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.theme.glassCard

// One multi-question ask (EXP-249): a claude-style stepper that shows ONE step
// at a time — "Question 2 of 3" — and advances the moment a step's answer is
// sent (web parity; the 5s no-ack timeout rolls it back), ending on the ask's
// final submit step. Once every step is answered the card collapses into the
// answered summary.
// EXP-820: back and forth — while the ask is still OPEN (`askComplete` false)
// an answered step row re-opens for a new answer: it renders expanded with the
// recorded answer pre-selected, the current step folds to one muted line, and
// the new answer goes out on the EDITED step's wire id (the engine re-records
// it and resolves that step again without moving the stepper).
@Composable
internal fun QuestionStepperCard(
    askId: String,
    steps: List<AgentFeedItem.Question>,
    /** Lock keys of the steps whose answer is out (sent or acknowledged). */
    answered: Set<String>,
    activeQuestionIds: Set<Long>,
    answerEnabled: Boolean,
    answerStates: Map<String, AnswerState>,
    /** EXP-588: lock key → the locally picked answer summary. */
    answerLabels: Map<String, String>,
    onAnswer: (AgentFeedItem.Question, List<String>, String?) -> Unit,
) {
    val complete = remember(steps) { askComplete(steps) }
    // A finished (or dismissed) ask shows its summary whatever its locks say.
    val current = remember(steps, answered, complete) {
        if (complete) null else currentStepperStep(steps, answered)
    }
    // EXP-820: the wire id of the answered step re-opened for editing.
    var editingStep by remember(askId) { mutableStateOf<String?>(null) }
    // The rows that may be re-answered: answered here or resolved by the
    // engine, not the one showing, and not mid-send (a locked card refuses a
    // second frame anyway) — only while the ask is open and this viewer may
    // answer at all.
    val editable = remember(steps, answered, answerStates, current, complete, answerEnabled) {
        if (!answerEnabled || complete) {
            emptySet()
        } else {
            steps.filter { step ->
                step.id != current?.id &&
                    (step.resolved || step.wireId in answered) &&
                    !answerStates[step.wireId].locksCard()
            }.map { it.wireId }.toSet()
        }
    }
    val editing = editingStep?.takeIf { it in editable }?.let { id -> steps.first { it.wireId == id } }
    val onEditStep: (AgentFeedItem.Question) -> Unit = { editingStep = it.wireId }
    val total = steps.firstOrNull { it.total != null }?.total ?: steps.count { it.index != null }
    if (editing != null) {
        val at = steps.indexOf(editing)
        val answeredHere = { step: AgentFeedItem.Question -> step.resolved || step.wireId in answered }
        val before = steps.subList(0, at).filter(answeredHere)
        val after = steps.subList(at + 1, steps.size).filter { it.id != current?.id && answeredHere(it) }
        QuestionCard(
            item = editing,
            // Answerable although resolved: the engine re-records the step.
            active = true,
            answerEnabled = answerEnabled,
            state = answerStates[editing.wireId],
            stepLabel = editing.index?.takeIf { total > 1 }?.let { "$it of $total" },
            stepHeading = "Question",
            priorSteps = before,
            priorAnswers = before.map { stepAnswer(it, answerLabels) },
            trailingSteps = after,
            trailingAnswers = after.map { stepAnswer(it, answerLabels) },
            editableSteps = editable,
            onEditStep = onEditStep,
            editing = true,
            foldedCurrent = current,
            onBackToCurrent = { editingStep = null },
            localAnswer = answerLabels[editing.wireId],
            onAnswer = { keys, text ->
                onAnswer(editing, keys, text)
                editingStep = null
            },
        )
        return
    }
    if (current == null) {
        AnsweredAskCard(steps, answerLabels, complete, editable, onEditStep)
        return
    }
    // EXP-588 (web/iOS parity): the steps already answered stay visible above
    // the current one — the question folded to one line next to its answer.
    val prior = remember(steps, current) { steps.takeWhile { it.id != current.id } }
    QuestionCard(
        item = current,
        active = current.id in activeQuestionIds,
        answerEnabled = answerEnabled,
        state = answerStates[current.wireId],
        // Web `AskStepperCard`: "k of n" beside the heading, the review step
        // (no index) says how many questions it closes.
        stepLabel = when {
            total <= 1 -> null
            current.index != null -> "${current.index} of $total"
            else -> "$total questions"
        },
        stepHeading = if (current.index != null) "Question" else "Review answers",
        priorSteps = prior,
        priorAnswers = prior.map { stepAnswer(it, answerLabels) },
        editableSteps = editable,
        onEditStep = onEditStep,
        localAnswer = answerLabels[current.wireId],
        onAnswer = { keys, text -> onAnswer(current, keys, text) },
    )
}

/** A step's answer for display: the desktop-resolved text, else what this
 *  client picked (EXP-588); null = answered elsewhere, unknown here. */
private fun stepAnswer(step: AgentFeedItem.Question, answerLabels: Map<String, String>): String? =
    step.answer?.takeIf { it.isNotBlank() } ?: answerLabels[step.wireId]

/** One already-answered step of a stepper: the question on the left, folded
 *  to one line, the answer on the right (web `AnsweredStepRow` parity).
 *  EXP-820: with [onEdit] the row is a button that re-opens the step, and
 *  says so with a trailing pencil. */
@Composable
private fun AnsweredStepRow(
    step: AgentFeedItem.Question,
    answer: String?,
    onEdit: (() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (onEdit != null) {
                    Modifier
                        .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                        .clickable(role = Role.Button, onClick = onEdit)
                } else {
                    Modifier
                },
            ),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiCheck,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = LiveGreen,
        )
        Text(
            step.header?.takeIf { it.isNotBlank() } ?: step.text,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        Text(
            answer?.takeIf { it.isNotBlank() } ?: PlanCard.Copy.ANSWERED,
            modifier = Modifier.widthIn(max = 180.dp),
            style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Medium),
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
            textAlign = TextAlign.End,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (onEdit != null) {
            Icon(
                ExpIcons.uiEdit,
                contentDescription = "Change answer",
                modifier = Modifier.size(12.dp).padding(top = 1.dp),
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** EXP-820: the ask's CURRENT step folded to one muted line while an earlier
 *  step is being re-answered; tapping it returns to the current step. */
@Composable
private fun FoldedStepRow(step: AgentFeedItem.Question, onClick: (() -> Unit)?) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .then(
                if (onClick != null) {
                    Modifier
                        .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                        .clickable(role = Role.Button, onClick = onClick)
                } else {
                    Modifier
                },
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiChevronRight,
            contentDescription = null,
            modifier = Modifier.size(13.dp),
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
        )
        Text(
            step.header?.takeIf { it.isNotBlank() } ?: step.text,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

// Every step of a fully answered ask, each with the answer it got. EXP-820:
// until the ask COMPLETES (its submit step resolves) the agent is still
// working through it — the spinner says so — and a step can still be
// re-opened for a new answer ([editable]).
@Composable
private fun AnsweredAskCard(
    steps: List<AgentFeedItem.Question>,
    answerLabels: Map<String, String>,
    complete: Boolean,
    editable: Set<String>,
    onEditStep: (AgentFeedItem.Question) -> Unit,
) {
    AskCard(
        plan = false,
        heading = "Question",
        meta = steps.size.takeIf { it > 1 }?.let { "$it questions" },
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            steps.forEach { step ->
                val onEdit = if (step.wireId in editable) ({ onEditStep(step) }) else null
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(
                            if (onEdit != null) {
                                Modifier
                                    .clip(RoundedCornerShape(DesignTokens.Radius.Sm))
                                    .clickable(role = Role.Button, onClick = onEdit)
                            } else {
                                Modifier
                            },
                        ),
                    verticalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    Text(
                        step.header?.takeIf { it.isNotBlank() } ?: step.text,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.Top,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Box(modifier = Modifier.weight(1f)) {
                            AnsweredRow(stepAnswer(step, answerLabels))
                        }
                        if (onEdit != null) {
                            Icon(
                                ExpIcons.uiEdit,
                                contentDescription = "Change answer",
                                modifier = Modifier.size(12.dp).padding(top = 1.dp),
                                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            )
                        }
                    }
                }
            }
            if (!complete) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    InlineSpinner(
                        size = 12.dp,
                        strokeWidth = 2.dp,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Text(
                        "Waiting for the agent…",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    )
                }
            }
        }
    }
}

/** N-12: an AskCard drawn inside THE Dock's sheet: no glass, no header. */
internal val LocalAskCardPlain = androidx.compose.runtime.staticCompositionLocalOf { false }

/** #EXP-1464 (chat-row-action.json): the trailing slot of an [AskCard]'s
 *  label line (an expanded session row's `Open chat`); null = none. */
internal val LocalAskCardTrailing = androidx.compose.runtime.compositionLocalOf<(@Composable () -> Unit)?> { null }

/**
 * EXP-1191: the ask's chrome, web `AskCard` parity — ONE glass card (12dp
 * padding) holding ONE top-aligned row: the 14dp glyph (a question's semantic
 * yellow help, a plan's glyph in the primary paint — EXP-820: never blue)
 * nudged 2dp down onto the first text line, then the column every line of
 * the card lives in, so the options indent under the text, not the glyph.
 * [heading] (12sp medium, tinted like the glyph) and the stepper's [meta]
 * caption sit 4dp above the content.
 */
@Composable
internal fun AskCard(
    plan: Boolean,
    heading: String?,
    meta: String?,
    modifier: Modifier = Modifier,
    /** #EXP-1561 (waiting-cards.json DISMISS): THE × at the top-right. */
    onDismiss: (() -> Unit)? = null,
    /** #EXP-1562: a header chip scrolled here: the focus ring, fading out. */
    highlighted: Boolean = false,
    /** #NEW-146 (elicitation-card.json): a glyph before [heading] (the
     *  asking server's `icons.server`), in the heading's tint. */
    headingIcon: androidx.compose.ui.graphics.vector.ImageVector? = null,
    headingTestTag: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    // N-12: inside THE Dock's sheet the header is the sheet's own; the card
    // draws its content alone.
    if (LocalAskCardPlain.current) {
        Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp)) { content() }
        return
    }
    val tint = if (plan) MaterialTheme.colorScheme.primary else DesignTokens.Semantic.Yellow
    // #EXP-1562: the 2dp focus ring; lit fast, fading out slow (web 150 / 500 ms).
    val ringAlpha by androidx.compose.animation.core.animateFloatAsState(
        targetValue = if (highlighted) 1f else 0f,
        animationSpec = tween(if (highlighted) 150 else 500),
        label = "card-highlight",
    )
    val ringShape = RoundedCornerShape(GlassTokens.CardRadius)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .glassCard()
            .then(
                if (ringAlpha > 0f) {
                    Modifier.border(2.dp, DesignTokens.Palette.Ring.copy(alpha = ringAlpha), ringShape)
                } else {
                    Modifier
                },
            )
            .padding(12.dp),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (plan) ExpIcons.codingPlan else ExpIcons.uiHelp,
            contentDescription = null,
            modifier = Modifier.padding(top = 2.dp).size(14.dp),
            tint = tint,
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            val trailing = LocalAskCardTrailing.current
            // #EXP-1464: a question card carrying a trailing link names
            // itself (`Question`, the glyph's tint) left of it.
            val heading = heading ?: if (trailing != null && !plan) com.exponential.app.domain.AskDock.Copy.QUESTION else null
            if (heading != null || meta != null || trailing != null) {
                Row(
                    modifier = if (trailing != null) Modifier.fillMaxWidth() else Modifier,
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (heading != null && headingIcon != null) {
                        Row(
                            modifier = Modifier.weight(1f, fill = trailing != null)
                                .then(if (headingTestTag != null) Modifier.testTag(headingTestTag) else Modifier),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Icon(headingIcon, contentDescription = null, modifier = Modifier.size(12.dp), tint = tint)
                            Text(
                                heading,
                                style = MaterialTheme.typography.labelSmall.copy(
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.Medium,
                                ),
                                color = tint,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    } else if (heading != null) {
                        Text(
                            heading,
                            // A trailing link sits at the line's end.
                            modifier = Modifier.weight(1f, fill = trailing != null),
                            style = MaterialTheme.typography.labelSmall.copy(
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                            ),
                            color = tint,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (meta != null) {
                        Text(
                            meta,
                            modifier = Modifier.weight(1f, fill = false),
                            style = MaterialTheme.typography.labelSmall.copy(fontSize = 11.sp),
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    if (trailing != null) {
                        if (heading == null) Spacer(Modifier.weight(1f))
                        trailing()
                    }
                }
            }
            // The slot is this card's own: nothing inside inherits it.
            androidx.compose.runtime.CompositionLocalProvider(LocalAskCardTrailing provides null) { content() }
        }
        if (onDismiss != null) CardDismissButton(onDismiss)
    }
}

/** #EXP-1561 (waiting-cards.json DISMISS): the card's ONE small ghost ×
 *  (`icons.dismiss`, `copy.dismiss`, `testIds.dismiss`), the unqueue ×'s size;
 *  a press dismisses at once. */
@Composable
internal fun CardDismissButton(
    onDismiss: () -> Unit,
    /** Into a card's corner; off in a row (#EXP-1662's plan row). */
    corner: Boolean = true,
) {
    Box(
        modifier = Modifier
            .then(if (corner) Modifier.offset(x = 4.dp, y = (-4).dp) else Modifier)
            .size(24.dp)
            .clip(CircleShape)
            .clickable(
                role = Role.Button,
                onClickLabel = com.exponential.app.domain.WaitingCards.Copy.DISMISS,
                onClick = onDismiss,
            )
            .testTag(com.exponential.app.domain.WaitingCards.TestIds.DISMISS),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            ExpIcons.uiClose,
            contentDescription = com.exponential.app.domain.WaitingCards.Copy.DISMISS,
            tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            modifier = Modifier.size(12.dp),
        )
    }
}

/** #EXP-1561: a DISMISSED card = ONE quiet muted line in THE card frame
 *  (`testIds.dismissed`): the kind icon, `line.label` (#FEED-344:
 *  `Withdrawn` for a card its session withdrew), the card's title,
 *  truncated; a withdrawal's reason = one more muted line under it (2 lines
 *  at most); no body, no ×, no options (the superseded line's look). */
@Composable
internal fun DismissedCardLine(
    plan: Boolean,
    title: String,
    modifier: Modifier = Modifier,
    line: com.exponential.app.domain.WaitingCards.DismissedLine =
        com.exponential.app.domain.WaitingCards.dismissedLine(false, null),
) {
    val muted = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    val tint = if (plan) MaterialTheme.colorScheme.primary else DesignTokens.Semantic.Yellow
    Row(
        modifier = modifier
            .fillMaxWidth()
            .glassCard()
            .alpha(0.8f)
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .testTag(com.exponential.app.domain.WaitingCards.TestIds.DISMISSED),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (plan) ExpIcons.codingPlan else ExpIcons.uiHelp,
            contentDescription = null,
            tint = tint,
            modifier = Modifier.size(14.dp),
        )
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                line.label,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Medium),
                color = muted,
                maxLines = 1,
            )
            if (title.isNotEmpty()) {
                Text(
                    title,
                    modifier = Modifier.weight(1f, fill = false),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp),
                    color = muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        line.reason?.let { reason ->
            Text(
                reason,
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp),
                color = muted,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        }
    }
}

/** #EXP-1561: THE dismiss path a host offers its WAITING cards
 *  (`sessions.answer({messageId, dismissed: true})`); null = no ×. */
internal val LocalCardDismiss =
    androidx.compose.runtime.compositionLocalOf<((messageId: String, settled: (Boolean) -> Unit) -> Unit)?> { null }

/** #EXP-1562 (waiting-cards.json CHIPS): the card id a waiting chip scrolled
 *  to; THE card with that id wears the focus ring (null = none). */
internal val LocalCardHighlight = androidx.compose.runtime.compositionLocalOf<String?> { null }

/** #EXP-1562: a waiting chip's pick: scroll the conversation to card [id]
 *  ([nonce] = a fresh pick of the same card scrolls again). waiting-cards.json
 *  DEEP LINKS: THE pending deep link, taken at [takenAtMs] (uptime): the
 *  transcript drives it ([rememberDeepLink]) and reports it settled through
 *  [LocalCardScrollSettled]. */
data class CardScrollRequest(
    val id: String,
    val nonce: Int,
    val takenAtMs: Long = android.os.SystemClock.uptimeMillis(),
)

/** DEEP LINKS: the transcript's word that the pending link settled (rang,
 *  missing, or dropped by the reader's own scroll); the host clears it. */
internal val LocalCardScrollSettled = androidx.compose.runtime.compositionLocalOf<((CardScrollRequest) -> Unit)?> { null }

/** DEEP LINKS: whether the chat around this feed holds older MESSAGES than it
 *  loaded (a card older than the newest page pages in through Load earlier). */
val LocalChatMessagesMore = androidx.compose.runtime.compositionLocalOf { false }

/** #EXP-1562: the pending scroll request the conversation list consumes. */
/** #EXP-1732: rows a host draws at the END of a session view's main
 *  transcript, and under its empty-feed placeholder (a chat root's settled
 *  suggestions card); null = none. */
internal val LocalFeedFooter = androidx.compose.runtime.compositionLocalOf<(@Composable () -> Unit)?> { null }

/** #EXP-1380: the chat around this feed widens its loaded MESSAGES with every
 *  Load earlier here (TS `loadEarlierMessages`); null = no chat (a raw session). */
val LocalLoadEarlierMessages = androidx.compose.runtime.compositionLocalOf<(() -> Unit)?> { null }

internal val LocalCardScrollRequest = androidx.compose.runtime.compositionLocalOf<CardScrollRequest?> { null }

// An interactive question (EXP-78): AskUserQuestion step / plan approval. While
// the card is answerable, option rows send their keys in ONE semantic `answer`
// frame keyed by the card's wire id; stale, view-only and id-less cards render
// options as plain rows. A tapped card locks IMMEDIATELY (EXP-249) and stays
// locked through the desktop's answer_ack, so an answer can never be
// double-sent. planMode cards (EXP-97) get a dedicated "Plan ready"
// presentation with the first option as the primary approve action and the plan
// rendered as markdown — labels/keys always come from the wire options.
// EXP-820: the card is the WHOLE input while it waits (the composer hides): a
// free-text row ("Type something.") and a plan's reject row expand an inline
// field in place of the composer, and an answered step of an open ask
// re-opens for a new answer ([editing]).
@Composable
internal fun QuestionCard(
    item: AgentFeedItem.Question,
    /** Still answerable per the feed — the session is blocked on this card. */
    active: Boolean,
    /** Live (and not ended) — whether this client may answer at all. */
    answerEnabled: Boolean,
    /** This client's send state — non-null means the card is locked. */
    state: AnswerState?,
    /** The stepper's "2 of 3" caption beside the heading (web `meta`). */
    stepLabel: String?,
    onAnswer: (List<String>, String?) -> Unit,
    /** EXP-820: (reject key, feedback) — a plan rejected WITH text: the key
     *  answers the card and the text goes out as the next message. */
    onPlanFollowUp: (String, String) -> Unit = { _, _ -> },
    /** The ask's already-answered steps, summarized above this one (EXP-588). */
    priorSteps: List<AgentFeedItem.Question> = emptyList(),
    /** Per prior step: its answer text, or null when unknown here. */
    priorAnswers: List<String?> = emptyList(),
    /** EXP-820: answered steps AFTER this one (an earlier step re-opened for
     *  editing sits above them), summarized under the options. */
    trailingSteps: List<AgentFeedItem.Question> = emptyList(),
    trailingAnswers: List<String?> = emptyList(),
    /** EXP-820: wire ids of the answered steps that may be re-opened. */
    editableSteps: Set<String> = emptySet(),
    onEditStep: (AgentFeedItem.Question) -> Unit = {},
    /** EXP-820: this card is an already-answered step re-opened for a new
     *  answer — the options render although resolved, the recorded answer
     *  pre-selected. */
    editing: Boolean = false,
    /** EXP-820: while editing, the ask's current step folded to one line. */
    foldedCurrent: AgentFeedItem.Question? = null,
    onBackToCurrent: (() -> Unit)? = null,
    /** What this client picked for THIS card — the resolved row's fallback
     *  when the desktop's resolution carried no answer text (EXP-588). */
    localAnswer: String? = null,
    /** A stepper step's heading when the question carries no header (web
     *  `Question` / `Review answers`). */
    stepHeading: String? = null,
) {
    // Both keyed on the card id: the stepper reuses ONE card slot across the
    // ask's steps, so an unkeyed `expanded` leaked a "Show more" from a long
    // step onto the next one (EXP-274).
    var expanded by remember(item.id) { mutableStateOf(false) }
    val recorded = item.answer?.takeIf { it.isNotBlank() } ?: localAnswer
    // EXP-820: a re-opened step starts from what it was answered with — the
    // matching rows selected, a typed answer back in its inline field.
    val typed = if (editing) typedAnswer(item, recorded) else null
    var picked by remember(item.id, editing) {
        mutableStateOf(if (editing) recordedKeys(item, recorded) else emptySet())
    }
    // EXP-820: the option whose inline field is open, and its text.
    var inlineKey by remember(item.id, editing) {
        mutableStateOf(if (typed != null) item.options.firstOrNull { it.freeText }?.key else null)
    }
    var inlineText by remember(item.id, editing) { mutableStateOf(typed.orEmpty()) }
    // A Failed state does NOT lock (EXP-334) — the card is answerable again
    // and renders the retry hint below instead of the sent row.
    val locked = state.locksCard()
    val answerable = active && answerEnabled && !locked
    // N-12: inside THE Dock's sheet the whole body shows (the sheet scrolls).
    val docked = LocalAskCardPlain.current
    // Web `AskCard` parity (EXP-1191): ONE glass card, the glyph INSIDE it
    // beside the text, everything else — heading, body, options, status
    // lines — in the column the glyph leads, so options indent under the text.
    AskCard(
        plan = item.planMode,
        heading = if (item.planMode) "Plan ready" else item.header?.takeIf { it.isNotBlank() } ?: stepHeading,
        meta = stepLabel,
        // EXP-627: the store slide's pop-out rect is measured off the
        // question card (`PopRects`), iOS parity.
        modifier = Modifier.testTag("agent-feed-question"),
    ) {
        if (priorSteps.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                priorSteps.forEachIndexed { position, step ->
                    AnsweredStepRow(
                        step,
                        priorAnswers.getOrNull(position),
                        onEdit = if (step.wireId in editableSteps) ({ onEditStep(step) }) else null,
                    )
                }
            }
        }
        if (docked || item.planMode) {
            // The plan is GFM markdown — always fully rendered, never
            // folded behind a Show more (EXP-197).
            MarkdownView(item.text)
        } else {
            FoldableMarkdown(item.text, expanded) { expanded = !expanded }
        }
        if (item.resolved && !editing) {
            // Resolved (EXP-197/EXP-249): the answer replaces the options.
            Box(Modifier.padding(top = 4.dp)) { AnsweredRow(recorded) }
        } else Column(
            // Web `mt-2 gap-1`: the options 8dp under the body (the
            // column's 4dp + this 4dp), stacked 4dp apart.
            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            // EXP-788: ONE option list on every client — full-width
            // buttons with a numbered chip (1..9, the row's POSITION, the
            // digit a keyboard client presses), the description under the
            // label, and the plan's plain "Yes" (index 0 since EXP-788)
            // promoted as the primary button. EXP-820: a free-text row
            // and the plan's reject row (its LAST option) open an inline
            // field under themselves instead of sending at once.
            val options = item.options
            options.forEachIndexed { index, option ->
                val selected = option.key in picked
                val planReject = item.planMode && index == options.lastIndex
                val inline = option.freeText || planReject
                val fieldOpen = inline && inlineKey == option.key
                QuestionOptionButton(
                    option = option,
                    ordinal = index + 1,
                    primary = item.planMode && index == 0,
                    selected = selected || fieldOpen,
                    checked = if (item.multiSelect) selected else null,
                    enabled = answerable,
                    dimmed = locked,
                    onClick = {
                        when {
                            // Tapping the row again folds its field.
                            inline -> inlineKey = if (fieldOpen) null else option.key
                            item.multiSelect -> {
                                // Every picked key goes out at once when the
                                // card submits.
                                picked = if (selected) picked - option.key
                                else picked + option.key
                            }
                            else -> {
                                picked = setOf(option.key)
                                onAnswer(listOf(option.key), null)
                            }
                        }
                    },
                )
                if (fieldOpen) {
                    val text = inlineText.trim()
                    InlineAnswerField(
                        value = inlineText,
                        onValueChange = { inlineText = it },
                        placeholder = if (planReject) PLAN_FEEDBACK_PLACEHOLDER else FREE_TEXT_ANSWER_PLACEHOLDER,
                        // A plan's reject sends with or without feedback
                        // (empty = the plain reject the row used to be); a
                        // typed answer needs text.
                        sendEnabled = answerable && (planReject || text.isNotEmpty()),
                        onSend = {
                            when {
                                planReject && text.isNotEmpty() -> onPlanFollowUp(option.key, text)
                                planReject -> onAnswer(listOf(option.key), null)
                                item.multiSelect -> onAnswer((picked + option.key).toList(), text)
                                else -> onAnswer(listOf(option.key), text)
                            }
                        },
                    )
                }
            }
            if (item.multiSelect && (answerable || locked)) {
                // One frame carrying every picked key — plus the free-text
                // row when its field holds a reply (EXP-820).
                val freeKey = inlineKey?.takeIf { inlineText.isNotBlank() }
                val keys = picked.toList() + listOfNotNull(freeKey)
                val enabled = answerable && keys.isNotEmpty()
                GlassPill(
                    "Submit",
                    size = PillSize.Sm,
                    mode = PillMode.Select,
                    selected = true,
                    enabled = enabled,
                    onClick = { onAnswer(keys, freeKey?.let { inlineText.trim() }) },
                )
            }
            if (editing && onBackToCurrent != null) {
                TextButton(
                    onClick = onBackToCurrent,
                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp),
                    modifier = Modifier.height(28.dp),
                ) {
                    Text(
                        BACK_TO_CURRENT_STEP_LABEL,
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                    )
                }
            }
        }
        if (trailingSteps.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                trailingSteps.forEachIndexed { position, step ->
                    AnsweredStepRow(
                        step,
                        trailingAnswers.getOrNull(position),
                        onEdit = if (step.wireId in editableSteps) ({ onEditStep(step) }) else null,
                    )
                }
            }
        }
        if (foldedCurrent != null) {
            FoldedStepRow(foldedCurrent, onClick = onBackToCurrent)
        }
        if (locked) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // Locked until the synced row flips: ONE in-flight caption
                // ×4 (plan-card.json `copy.answering`, web `AskPrompt`).
                InlineSpinner(
                    size = 12.dp,
                    strokeWidth = 2.dp,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    PlanCard.Copy.ANSWERING,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                )
            }
        } else if (state == AnswerState.Failed && answerable) {
            // The optimistic lock expired with no `answer_ack` — say WHY
            // the step re-surfaced instead of silently rolling back
            // (EXP-334, web parity).
            Text(
                "No confirmation from the desktop. Pick again to retry.",
                style = MaterialTheme.typography.labelSmall,
                color = ConnectingYellow,
            )
        } else if (active && !answerEnabled) {
            Text(
                if (item.planMode) {
                    "Waiting for approval. You're viewing read-only."
                } else {
                    "Waiting for an answer. You're viewing read-only."
                },
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        }
    }
}

/** EXP-820: the option keys a recorded answer names — the rows whose label
 *  equals it (a multi-select answer lists its labels joined by ", ") — or,
 *  when no label matches, the free-text row that carried a typed answer. */
private fun recordedKeys(item: AgentFeedItem.Question, answer: String?): Set<String> {
    if (answer.isNullOrBlank()) return emptySet()
    val parts = if (item.multiSelect) answer.split(", ") else listOf(answer)
    val keys = item.options.filter { it.label in parts }.map { it.key }.toSet()
    if (keys.isNotEmpty()) return keys
    return setOfNotNull(item.options.firstOrNull { it.freeText }?.key)
}

/** EXP-820: the recorded answer when it was TYPED — no option label matches
 *  it and the card has a free-text row to hold it; null otherwise. */
private fun typedAnswer(item: AgentFeedItem.Question, answer: String?): String? {
    if (answer.isNullOrBlank()) return null
    if (item.options.none { it.freeText }) return null
    val parts = if (item.multiSelect) answer.split(", ") else listOf(answer)
    return if (item.options.any { it.label in parts }) null else answer
}

/**
 * EXP-820: the inline field a free-text or plan-reject row opens — the
 * composer's own look (a borderless glass field, the round Send glyph), taking
 * focus (and the keyboard) as it appears; the IME's Send action is the button.
 */
@Composable
private fun InlineAnswerField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    sendEnabled: Boolean,
    onSend: () -> Unit,
) {
    val focusRequester = remember { FocusRequester() }
    LaunchedEffect(Unit) { focusRequester.requestFocus() }
    val shape = RoundedCornerShape(GlassTokens.RowRadius)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(GlassTokens.RowFill, shape)
            .border(GlassTokens.Hairline, GlassTokens.StrokeActive, shape)
            .padding(start = 4.dp, end = 2.dp),
        verticalAlignment = Alignment.Bottom,
    ) {
        GlassTextField(
            value = value,
            onValueChange = onValueChange,
            modifier = Modifier
                .weight(1f)
                .focusRequester(focusRequester),
            placeholder = placeholder,
            maxLines = 4,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { if (sendEnabled) onSend() }),
            containerColor = Color.Transparent,
            // The row owns the chrome; the field is just its text.
            bordered = false,
        )
        ComposerSubmitButton(
            ExpIcons.uiSubmit,
            contentDescription = "Send",
            onClick = onSend,
            enabled = sendEnabled,
        )
    }
}

// The chosen answer of a resolved card — a dismissed ask carries none.
@Composable
internal fun AnsweredRow(answer: String?) {
    Row(
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            ExpIcons.uiCheck,
            contentDescription = null,
            modifier = Modifier.size(13.dp).padding(top = 1.dp),
            tint = LiveGreen,
        )
        SelectionContainer {
            Text(
                answer?.takeIf { it.isNotBlank() } ?: PlanCard.Copy.ANSWERED,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

/**
 * EXP-788: one option of a question or plan card as a REAL button — the same
 * row web, iOS and the IDE draw. [ordinal] is the row's 1-based position; it
 * is chipped for 1..9 only (the digits a keyboard client can press), a longer
 * list keeps its rows bare. EXP-820 (styleguide, no blue): [primary] (the
 * plan's plain "Yes") is the app's ONE emphatic paint — the solid primary fill
 * with dark content, like `glassButton(primary = true)` — and a [selected]
 * row lifts to the glass active fill + stroke. A multi-select row leads with
 * its checkbox ([checked]); the number chip TRAILS every row (EXP-1191).
 */
@Composable
internal fun QuestionOptionButton(
    option: QuestionOption,
    ordinal: Int,
    primary: Boolean,
    selected: Boolean,
    checked: Boolean?,
    enabled: Boolean,
    /** Locked: the answer is out and the row waits on the ack. */
    dimmed: Boolean,
    onClick: () -> Unit,
    /** EXP-1280 (plan-card.json `card`): a picked SINGLE-choice row trails a
     *  foreground check (no leading dot). */
    trailingCheck: Boolean = false,
    /** EXP-1280: a CLOSED card's row — true = a pick (a leading emerald check
     *  on the active fill), false = the rest (muted at `inertOpacity`, no
     *  fill); null = a live row. */
    closed: Boolean? = null,
) {
    val shape = RoundedCornerShape(PlanCard.Look.ROW_RADIUS.dp)
    val content = if (primary) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface
    val rest = closed == false
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (dimmed) PlanCard.Look.INERT_OPACITY else 1f)
            .clip(shape)
            .background(
                when {
                    primary -> MaterialTheme.colorScheme.primary
                    rest -> Color.Transparent
                    selected || closed == true -> GlassTokens.RowFillActive
                    else -> GlassTokens.RowFill
                },
                shape,
            )
            .then(
                // The solid primary fill has no hairline (the pill's rule);
                // an outline row wears the glass card stroke (web `outline`).
                if (primary || rest) {
                    Modifier
                } else {
                    Modifier.border(
                        GlassTokens.Hairline,
                        if (selected || closed == true) GlassTokens.StrokeActive else GlassTokens.StrokeCard,
                        shape,
                    )
                },
            )
            .then(
                if (enabled && closed == null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier,
            )
            .heightIn(min = PlanCard.Look.ROW_MIN_HEIGHT.dp)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (closed != null) {
            // The closed look (web `PlanCardOptions` closed): the check slot
            // stays reserved so the labels line up.
            Box(Modifier.size(14.dp), contentAlignment = Alignment.Center) {
                if (closed) {
                    Icon(ExpIcons.uiCheck, contentDescription = null, modifier = Modifier.size(14.dp), tint = LiveGreen)
                }
            }
        } else if (checked != null) {
            // Multi-select: THE square checkbox (web `CheckboxMark`).
            ExpCheckbox(checked)
        }
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                option.label,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                color = if (rest) MaterialTheme.colorScheme.onSurfaceVariant else content,
                modifier = if (rest) Modifier.alpha(PlanCard.Look.INERT_OPACITY) else Modifier,
            )
            option.description?.takeIf { it.isNotBlank() }?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.labelSmall,
                    color = content.copy(alpha = if (primary) TextEmphasis.Secondary else TextEmphasis.Tertiary),
                    modifier = if (rest) Modifier.alpha(PlanCard.Look.INERT_OPACITY) else Modifier,
                )
            }
        }
        if (trailingCheck) {
            Icon(ExpIcons.uiCheck, contentDescription = null, modifier = Modifier.size(14.dp), tint = content)
        }
        if (ordinal in 1..9) {
            // EXP-1191 (web `kbd` parity): the number key TRAILS the row — a
            // small outlined chip (radius 4, 1dp stroke), monospace 10sp,
            // 16dp tall, muted; on the primary row primary-foreground /30.
            val chipShape = RoundedCornerShape(4.dp)
            Box(
                modifier = Modifier
                    .height(16.dp)
                    .border(
                        1.dp,
                        if (primary) content.copy(alpha = 0.3f) else GlassTokens.StrokeCard,
                        chipShape,
                    )
                    .padding(horizontal = 4.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    "$ordinal",
                    // The digit a keyboard client presses — monospace, like
                    // every other key in the app (web `font-mono`).
                    style = MaterialTheme.typography.labelSmall.copy(
                        fontFamily = ExpMono,
                        fontWeight = FontWeight.Normal,
                        fontSize = 10.sp,
                        lineHeight = 16.sp,
                    ),
                    color = if (primary) content.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}
