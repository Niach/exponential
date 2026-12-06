package com.exponential.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.Dock
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.locksCard
import com.exponential.app.ui.chat.AnsweringLine
import com.exponential.app.ui.chat.ApproveSplitButton
import com.exponential.app.ui.chat.AskAnswer
import com.exponential.app.ui.chat.CardButton
import com.exponential.app.ui.chat.CardButtonLook
import com.exponential.app.ui.chat.CardSurfaceHandle
import com.exponential.app.ui.chat.CardSurfaceView
import com.exponential.app.ui.markdown.LocalMarkdownImageClick
import com.exponential.app.ui.plan.PlanPictureGroup
import com.exponential.app.ui.chat.ChatAnswer
import com.exponential.app.ui.chat.ChatPlanDecision
import com.exponential.app.ui.chat.ChoiceBlock
import com.exponential.app.ui.chat.PlanAnswer
import com.exponential.app.ui.chat.PlanCardTiles
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.LocalInlineCodeStyle
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.ui.session.TranscriptBodyStyle
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch

// #EXP-2293: THE decision card ×Android (fixtures/decision-card.json; web
// packages/ui decision-card.tsx, desktop decision_card.rs, iOS
// DecisionCard.swift): the tree's waiting plan or question pinned OPEN in the
// Dock band right above the composer, paged (one step per page, a plan's
// Review last), folding to THE one-row DockCard. Quiet: the card surface, a
// hairline, the ONLY colour = the 6dp amber status dot. The model is the pure
// [DecisionCard]; the decision goes through THE answer path unchanged.

/** One waiting ask of the band: a `Plan` or `Question` row (+ the asking
 *  child's name in a chat; null = the viewed session or the root). */
data class DecisionAsk(val row: SessionTree.SessionChatRow, val sessionName: String? = null) {
    val id: String get() = row.id
}

/** What the band does with an ask: THE answer path. */
class DecisionActions(
    val onAnswer: ChatAnswer,
    val onDecidePlan: ChatPlanDecision,
    /** waiting-cards.json DISMISS (null = the viewer cannot dismiss). */
    val onDismiss: ((messageId: String, settled: (Boolean) -> Unit) -> Unit)?,
    /** THE plan page of a plan ask (sessionId, messageId). */
    val onOpenFull: ((sessionId: String, messageId: String) -> Unit)?,
)

/** The answers in progress of ONE card (picks, typed text, notes): shared by
 *  this client's band card and plan page, never synced. */
@Stable
class DecisionDraft {
    val picks = mutableStateMapOf<String, Set<String>>()

    /** #EXP-2324: the answer text fields with their carets, by key
     *  ([DecisionCard.customField], [DecisionCard.NOTES_FIELD]). */
    val fields = mutableStateMapOf<String, TextFieldValue>()

    /** #EXP-2324 ATTACH: THE card's ONE strip (pictures and files). */
    val attachments = mutableStateListOf<com.exponential.app.domain.PendingAttachment>()

    /** The field a pick or drop lands its marker in (null = none). */
    var target: String? = null

    fun text(field: String): String = fields[field]?.text.orEmpty()

    /** Review's notes = the decision's feedback. */
    val notes: String get() = text(DecisionCard.NOTES_FIELD)
}

/** The drafts of this process, per card id. */
object DecisionDrafts {
    private val drafts = HashMap<String, DecisionDraft>()

    fun of(cardId: String): DecisionDraft = synchronized(drafts) { drafts.getOrPut(cardId) { DecisionDraft() } }
}

/** THE PAGES of a card: the row's pages = planPages(card) (#EXP-2294;
 *  #EXP-2296: always set, never split from `row.plan`). */
fun decisionPages(row: SessionTree.SessionChatRow): List<DecisionCard.Page> = when (row) {
    is SessionTree.SessionChatRow.Plan -> DecisionCard.withoutTitleHeading(row.pages.map(DecisionCard::page))
    is SessionTree.SessionChatRow.Question -> row.pages?.map(DecisionCard::page)
        ?: listOf(DecisionCard.questionPage(row.question, row.options, row.multi, row.custom))
    else -> emptyList()
}

/** The card's kind, title, pages and steps. */
@Stable
class DecisionModel(val row: SessionTree.SessionChatRow) {
    val plan = row as? SessionTree.SessionChatRow.Plan
    val question = row as? SessionTree.SessionChatRow.Question
    val kind = if (plan != null) DecisionCard.Kind.Plan else DecisionCard.Kind.Question
    val pages = decisionPages(row)
    val steps = DecisionCard.steps(kind, pages)

    /** #EXP-2550: the questions THE CARD DRAWS (its pages', page order): what
     *  the picks, Review and `approveDisabled` all read, one source; never the
     *  row's own `questions` (a card from a skewed writer may disagree). */
    val questions: List<SessionTree.SessionChatRow.PlanQuestion> = pages.mapNotNull { page ->
        page.question?.let { SessionTree.SessionChatRow.PlanQuestion(it.id, it.prompt, it.multi, it.custom, it.options) }
    }
    val title: String = if (plan != null) {
        DecisionCard.planCardTitle(plan.title, pages).ifEmpty { AskDock.Copy.PLAN_READY }
    } else {
        // #EXP-2326: a question's title = its WHOLE prompt (the headline).
        pages.firstOrNull()?.question?.prompt.orEmpty().trim()
    }

    /** THE headline (decision-card.json, #EXP-2326): open or folded. */
    fun headline(folded: Boolean): DecisionCard.Headline = DecisionCard.decisionHeadline(kind, title, folded)
    val answered: Boolean = plan?.decision != null || question?.answered == true
    val surface: CardSurface? = plan?.surface ?: question?.surface

    /** The recorded answers of a closed card. */
    val recorded: Map<String, List<String>> = plan?.answers
        ?: question?.let { q -> (q.answers ?: q.answer?.let { listOf(it) })?.let { mapOf(DecisionCard.QUESTION_ID to it) } }
        ?: emptyMap()
}

/** A page question's answer now: its picks in option order; typed text joins
 *  a multi's picks and replaces a single's. */
internal fun DecisionDraft.answerOf(question: DecisionCard.PageQuestion): List<String> {
    val picked = question.options.map { it.label }.filter { it in picks[question.id].orEmpty() }
    val typed = text(DecisionCard.customField(question.id)).trim().takeIf { question.custom && it.isNotEmpty() } ?: return picked
    return if (question.multi) picked + typed else listOf(typed)
}

internal fun DecisionDraft.toggle(question: DecisionCard.PageQuestion, label: String) {
    val current = picks[question.id].orEmpty()
    picks[question.id] = when {
        label in current -> current - label
        question.multi -> current + label
        else -> setOf(label)
    }
}

internal fun DecisionDraft.answers(model: DecisionModel): Map<String, List<String>> =
    model.pages.mapNotNull { it.question }.associate { it.id to answerOf(it) }

private val Muted: Color
    @Composable get() = DesignTokens.Palette.MutedForeground

/** THE status dot: the card's ONLY colour. */
@Composable
fun DecisionStatusDot(modifier: Modifier = Modifier) {
    Box(
        modifier
            .size(DecisionCard.Layout.STATUS_DOT.dp)
            .clip(CircleShape)
            .background(DesignTokens.Semantic.Yellow),
    )
}

/** A ghost icon-xs glyph button (24dp, 14dp glyph). */
@Composable
private fun GhostGlyph(icon: ImageVector, label: String, tag: String, onClick: () -> Unit) {
    Box(
        modifier = Modifier
            .size(24.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label }
            .testTag(tag),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, modifier = Modifier.size(14.dp), tint = Muted)
    }
}

/**
 * THE decision card, open: the header (dot, `Needs you · Plan`, the counter,
 * the open-full and fold glyphs; the title), ONE step in the body (swipe
 * between steps; scrolls inside past `maxBodyFraction` of the window), the
 * footer (Back · the page dots · Next / Request changes · Approve; a
 * question: Dismiss · Send answer).
 */
@Composable
fun DecisionCardView(
    ask: DecisionAsk,
    actions: DecisionActions,
    modifier: Modifier = Modifier,
    onFold: (() -> Unit)? = null,
    initialStep: Int = 0,
) {
    val model = remember(ask.row) { DecisionModel(ask.row) }
    if (model.plan == null && model.question == null) return
    val draft = remember(ask.id) { DecisionDrafts.of(ask.id) }
    var step by remember(ask.id) { mutableIntStateOf(initialStep) }
    val surfaceHandle = remember(ask.id) { CardSurfaceHandle() }
    val shape = RoundedCornerShape(DecisionCard.Layout.RADIUS.dp)
    val maxBody = LocalConfiguration.current.screenHeightDp.dp * DecisionCard.Layout.MAX_BODY_FRACTION.toFloat()
    // #EXP-2324 ATTACH: a file drag over the card = the composer's drop look.
    val attach = rememberDecisionAttach(draft, enabled = !model.answered) { DecisionCard.stepField(model.steps, model.pages, step) }
    val over = attach.drop?.over == true
    val decider = rememberDecisionDecider(model, draft, actions, surfaceHandle)
    // #EXP-2390: a question card's free-text row sits PINNED under the body
    // (with the footer): never scrolled out of the bounded card; the prompt
    // and options scroll above it.
    val pinnedOther = model.question?.takeIf { !model.answered && model.steps.size == 1 }
        ?.let { model.pages.firstOrNull()?.question }?.takeIf { it.custom }
    // #EXP-2382 ANSWER MODE: THE composer types one of this card's fields.
    val answering = DecisionAnswerMode.target?.takeIf { it.rowId == ask.id && !model.answered }
    DecisionAnswerPublisher(ask.id, model, draft, attach, decider, answering, onStep = { step = it }, step = step)
    // Measured in the full layout: what the body may still take while answering.
    var chromeHeight by remember(ask.id) { mutableIntStateOf(0) }
    val density = androidx.compose.ui.platform.LocalDensity.current
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val room = if (constraints.hasBoundedHeight) with(density) { (constraints.maxHeight - chromeHeight).toDp().value.toDouble() } else Double.MAX_VALUE
        val compact = answering != null && chromeHeight > 0 && DecisionCard.answerCompact(room)
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .composerDropTarget(attach.drop)
                .clip(shape)
                .background(if (over) GlassComposerDefaults.DropFill else GlassTokens.OpaqueCardFill, shape)
                .border(GlassTokens.Hairline, if (over) GlassComposerDefaults.DropStroke else GlassTokens.StrokeCard, shape)
                .padding(DecisionCard.Layout.PADDING.dp)
                .testTag(DecisionCard.TestIds.CARD),
            verticalArrangement = Arrangement.spacedBy(DecisionCard.Layout.GAP.dp),
        ) {
            if (compact) {
                // Under `answerMinBody`: the header + the picked line; a tap leaves.
                DecisionHeaderRow(model, ask.sessionName, step, onOpenFull = null, onFold = onFold)
                DecisionPickedLine(model, draft, answering!!.field) { DecisionAnswerMode.leave(ask.id) }
                return@Column
            }
            var parts by remember(ask.id) { mutableIntStateOf(0) }
            DecisionHeader(
                model = model,
                sessionName = ask.sessionName,
                step = step,
                onOpenFull = if (model.plan != null && actions.onOpenFull != null) {
                    { actions.onOpenFull.invoke(model.plan.sessionId, model.plan.id) }
                } else {
                    null
                },
                onFold = onFold,
                modifier = Modifier.naturalHeight { parts = it },
            )
            DecisionPager(
                model = model,
                draft = draft,
                step = step,
                onStep = { step = it },
                maxHeight = maxBody,
                // #EXP-2376: header and footer pinned; short of room the BODY
                // gives way (scrolling inside), never the band's composer.
                modifier = Modifier.weight(1f, fill = false),
                surfaceHandle = surfaceHandle,
                attach = attach,
                answeringField = answering?.field,
                pinnedOther = pinnedOther != null,
            )
            pinnedOther?.let { question ->
                val field = DecisionCard.customField(question.id)
                AnswerFieldRow(
                    text = draft.text(field),
                    placeholder = PlanCard.Copy.CUSTOM,
                    label = "${question.prompt}: ${PlanCard.Copy.CUSTOM}",
                    active = answering?.field == field,
                    enabled = true,
                    testTag = DecisionCard.TestIds.ANSWER_FIELD,
                    onOpen = { DecisionAnswerMode.start(ask.id, field, 0) },
                )
            }
            // #EXP-2382: while the composer answers, the strip is the composer's.
            if (answering == null) DecisionAttachments(model, draft)
            var footer by remember(ask.id) { mutableIntStateOf(0) }
            Box(Modifier.naturalHeight { footer = it }) {
                DecisionFooterRow(
                    model = model,
                    draft = draft,
                    actions = actions,
                    step = step,
                    onStep = { step = it },
                    surfaceHandle = surfaceHandle,
                    decider = decider,
                )
            }
            val pad = with(density) { (DecisionCard.Layout.PADDING * 2 + DecisionCard.Layout.GAP * 2).dp.roundToPx() }
            LaunchedEffect(parts, footer, pad) { if (parts > 0 && footer > 0) chromeHeight = parts + footer + pad }
        }
    }
}

/** Reports a block's NATURAL height (a squeezed card still knows what its
 *  header and footer need); placed within the constraints. */
private fun Modifier.naturalHeight(onHeight: (Int) -> Unit): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(maxHeight = androidx.compose.ui.unit.Constraints.Infinity))
    onHeight(placeable.height)
    layout(placeable.width, placeable.height.coerceAtMost(constraints.maxHeight)) { placeable.place(0, 0) }
}

/** #EXP-2382: publishes what THE composer drives while it answers one of
 *  this card's fields; leaves answer mode when the card goes or is answered. */
@Composable
private fun DecisionAnswerPublisher(
    id: String,
    model: DecisionModel,
    draft: DecisionDraft,
    attach: DecisionAttach,
    decider: DecisionDecider,
    answering: AnswerTarget?,
    step: Int,
    onStep: (Int) -> Unit,
) {
    androidx.compose.runtime.DisposableEffect(id) { onDispose { DecisionAnswerMode.leave(id) } }
    LaunchedEffect(model.answered) { if (model.answered) DecisionAnswerMode.leave(id) }
    // The plan page's way back: the card on the field's step.
    LaunchedEffect(answering) {
        val target = answering ?: return@LaunchedEffect
        (target.step ?: DecisionCard.fieldStep(model.steps, target.field))?.let(onStep)
        draft.target = target.field
        draft.caretAtEnd(target.field)
    }
    if (answering == null) return
    val field = answering.field
    val send: () -> Unit = {
        when (DecisionCard.answerSend(model.kind, field)) {
            DecisionCard.AnswerSend.Answer -> decider.answerQuestion()
            DecisionCard.AnswerSend.Next -> {
                DecisionAnswerMode.leave(id)
                onStep((step + 1).coerceAtMost(model.steps.size - 1))
            }
            DecisionCard.AnswerSend.Leave -> DecisionAnswerMode.leave(id)
        }
    }
    val sendKind = DecisionCard.answerSend(model.kind, field)
    val binding = AnswerBinding(
        rowId = id,
        field = field,
        label = DecisionCard.answeringLabel(model.pages, model.title, field),
        draft = draft,
        picker = attach.picker,
        send = send,
        sendEnabled = if (sendKind == DecisionCard.AnswerSend.Answer) decider.canAnswer else decider.live,
        sending = decider.locked,
    )
    androidx.compose.runtime.SideEffect { DecisionAnswerMode.publish(binding) }
}

/** The compact card's line: the field's question's picks (Review: every
 *  question's), `copy.picked` or `copy.notAnswered`; a tap leaves. */
@Composable
private fun DecisionPickedLine(model: DecisionModel, draft: DecisionDraft, field: String, onLeave: () -> Unit) {
    val questions = model.pages.mapNotNull { it.question }
    val shown = if (field == DecisionCard.NOTES_FIELD) questions else questions.filter { DecisionCard.customField(it.id) == field }
    val labels = shown.flatMap { q -> q.options.map { it.label }.filter { it in draft.picks[q.id].orEmpty() } }
    Text(
        DecisionCard.pickedLine(labels),
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(DecisionCard.Layout.OPTION_ROW_RADIUS.dp))
            .clickable(role = Role.Button, onClick = onLeave)
            .padding(vertical = 4.dp),
        style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
        color = Muted,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** The header: row 1 = the dot, the muted caption, the counter and glyphs;
 *  row 2 = THE open headline (#EXP-2326): the whole title wrapped (a
 *  question's prompt as markdown) in its own scroll region capped at
 *  `maxTitleHeight`, so the body below keeps its room. */
@Composable
private fun DecisionHeader(
    model: DecisionModel,
    sessionName: String?,
    step: Int,
    onOpenFull: (() -> Unit)?,
    onFold: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        DecisionHeaderRow(model, sessionName, step, onOpenFull, onFold)
        DecisionHeadline(model.headline(folded = false))
    }
}

/** The header's row 1: the dot, the muted caption, the counter and glyphs. */
@Composable
private fun DecisionHeaderRow(
    model: DecisionModel,
    sessionName: String?,
    step: Int,
    onOpenFull: (() -> Unit)?,
    onFold: (() -> Unit)?,
) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(DecisionCard.Layout.HEADER_GAP.dp)) {
            DecisionStatusDot()
            Text(
                DecisionCard.caption(model.kind, sessionName),
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                color = Muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            DecisionCard.counter(step, model.steps.size)?.let {
                Text(
                    it,
                    modifier = Modifier.testTag(DecisionCard.TestIds.COUNTER),
                    style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal, fontFeatureSettings = "tnum"),
                    color = Muted,
                    maxLines = 1,
                )
            }
            if (onOpenFull != null) GhostGlyph(ExpIcons.uiFullscreen, DecisionCard.Copy.OPEN_FULL, DecisionCard.TestIds.OPEN_FULL, onOpenFull)
            if (onFold != null) GhostGlyph(ExpIcons.uiChevronDown, DecisionCard.Copy.FOLD, DecisionCard.TestIds.FOLD, onFold)
        }
}

/** The open headline's test tag (Android-only; not a contract id). */
internal const val DECISION_HEADLINE_TAG = "decision-card-headline"

/** THE open headline: wrapped, foreground (a plan's title semibold, a
 *  question's markdown regular); scrolls inside past its `maxHeight`. */
@Composable
private fun DecisionHeadline(headline: DecisionCard.Headline) {
    val style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    Box(
        Modifier
            .fillMaxWidth()
            .then(headline.maxHeight?.let { Modifier.heightIn(max = it.dp) } ?: Modifier)
            .verticalScroll(rememberScrollState())
            .testTag(DECISION_HEADLINE_TAG),
    ) {
        if (headline.markdown) {
            CompositionLocalProvider(
                LocalMarkdownBodyStyle provides TranscriptBodyStyle.copy(color = MaterialTheme.colorScheme.onSurface),
                LocalInlineCodeStyle provides MdStyle.Chat,
            ) {
                MarkdownView(PlanCard.withoutPendingUploads(headline.text))
            }
        } else {
            Text(
                headline.text,
                style = style,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = headline.lines ?: Int.MAX_VALUE,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** The body: one step per pager page (swipe), each scrolling inside below
 *  [maxHeight]. A step change from the footer animates the pager. */
@Composable
internal fun DecisionPager(
    model: DecisionModel,
    draft: DecisionDraft,
    step: Int,
    onStep: (Int) -> Unit,
    maxHeight: Dp,
    modifier: Modifier = Modifier,
    /** The plan page's measure (h2 page titles). */
    large: Boolean = false,
    surfaceHandle: CardSurfaceHandle = remember(model.row.id) { CardSurfaceHandle() },
    /** #EXP-2324: the card's attach host (its drop target). */
    attach: DecisionAttach? = null,
    /** #EXP-2382: the field THE composer answers (its row reads active). */
    answeringField: String? = null,
    /** #EXP-2382: a tap on an answer row (the plan page returns to the
     *  chat); null = THE band's composer answers it here. */
    onAnswerField: ((field: String, step: Int) -> Unit)? = null,
    /** #EXP-2390: the host draws the free-text row pinned under the body. */
    pinnedOther: Boolean = false,
) {
    val count = model.steps.size.coerceAtLeast(1)
    val open: (String, Int) -> Unit = onAnswerField ?: { field, at -> DecisionAnswerMode.start(model.row.id, field, at) }
    val pager = rememberPagerState(initialPage = step.coerceIn(0, count - 1)) { count }
    LaunchedEffect(step) {
        val target = step.coerceIn(0, count - 1)
        if (pager.currentPage != target) pager.animateScrollToPage(target)
    }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.distinctUntilChanged().collect { onStep(it) }
    }
    HorizontalPager(
        state = pager,
        pageSpacing = 16.dp,
        verticalAlignment = Alignment.Top,
        modifier = modifier.fillMaxWidth().heightIn(max = maxHeight).testTag(DecisionCard.TestIds.STEP),
    ) { index ->
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
            val at = model.steps.getOrNull(index)
            if (at == null || at.kind == DecisionCard.StepKind.Review) {
                DecisionReview(model, draft, onJump = onStep, large = large, answeringField = answeringField) { open(DecisionCard.NOTES_FIELD, index) }
            } else {
                DecisionPageBody(
                    model = model,
                    page = model.pages[at.index],
                    first = at.index == 0,
                    draft = draft,
                    large = large,
                    surfaceHandle = surfaceHandle,
                    answeringField = answeringField,
                    onAnswerField = { field -> open(field, index) },
                    pinnedOther = pinnedOther,
                )
            }
        }
    }
}

/** A page: its title (unless it IS the card's), its markdown (muted), then
 *  its question (the prompt, the quiet option rows, the free-text row). */
@Composable
private fun DecisionPageBody(
    model: DecisionModel,
    page: DecisionCard.Page,
    first: Boolean,
    draft: DecisionDraft,
    large: Boolean,
    surfaceHandle: CardSurfaceHandle,
    answeringField: String?,
    onAnswerField: (String) -> Unit,
    pinnedOther: Boolean = false,
) {
    val live = !model.answered
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        page.title?.trim()?.takeIf { it.isNotEmpty() && (large || it != model.title) }?.let {
            Text(
                it,
                style = MaterialTheme.typography.bodyMedium.copy(
                    fontSize = if (large) 20.sp else 14.sp,
                    fontWeight = FontWeight.SemiBold,
                ),
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
        page.text?.takeIf { it.isNotBlank() }?.let { text ->
            CompositionLocalProvider(
                LocalMarkdownBodyStyle provides TranscriptBodyStyle.copy(color = if (large) MaterialTheme.colorScheme.onSurface else Muted),
                LocalInlineCodeStyle provides MdStyle.Chat,
            ) {
                MarkdownView(PlanCard.withoutPendingUploads(text))
            }
        }
        // #EXP-2374: THE picture group under the text (pending / failed = THE tile).
        if (page.pictures.isNotEmpty()) {
            val open = LocalMarkdownImageClick.current
            PlanPictureGroup(page.pictures, onOpen = { src -> open?.invoke(src) })
        }
        if (first) {
            model.surface?.let { CardSurfaceView(it, surfaceHandle, inert = !live) }
        }
        // #EXP-2374: the page's own view in THE card surface frame: live, but
        // its data is never answered (its own handle, never snapshotted).
        page.surface?.let { pageSurface ->
            val pageHandle = remember(model.row.id, pageSurface) { CardSurfaceHandle() }
            CardSurfaceView(pageSurface, pageHandle, inert = !live)
        }
        page.question?.let { question ->
            DecisionQuestion(
                question = question,
                showPrompt = question.prompt.trim() != model.title || large,
                draft = draft,
                recorded = if (model.answered) model.recorded[question.id].orEmpty() else null,
                enabled = live,
                answeringField = answeringField,
                onAnswerField = onAnswerField,
                otherRow = !pinnedOther,
            )
        }
    }
}

/** A question: the prompt (caption semibold), THE quiet option rows (or the
 *  plan card's picture tiles), the free-text row. Closed = the recorded
 *  picks, inert. */
@Composable
private fun DecisionQuestion(
    question: DecisionCard.PageQuestion,
    showPrompt: Boolean,
    draft: DecisionDraft,
    recorded: List<String>?,
    enabled: Boolean,
    answeringField: String? = null,
    onAnswerField: (String) -> Unit = {},
    /** False = the card pins the free-text row under the body (#EXP-2390). */
    otherRow: Boolean = true,
) {
    val picked = recorded?.toSet() ?: draft.picks[question.id].orEmpty()
    Column(verticalArrangement = Arrangement.spacedBy(DecisionCard.Layout.OPTION_GAP.dp)) {
        if (showPrompt && question.prompt.trim().contains('\n')) {
            // A later page's markdown prompt (the card's own = the headline).
            CompositionLocalProvider(
                LocalMarkdownBodyStyle provides TranscriptBodyStyle.copy(color = Muted),
                LocalInlineCodeStyle provides MdStyle.Chat,
            ) {
                MarkdownView(PlanCard.withoutPendingUploads(question.prompt), modifier = Modifier.padding(bottom = 4.dp))
            }
        } else if (showPrompt) {
            Text(
                question.prompt,
                modifier = Modifier.padding(bottom = 4.dp),
                style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp, fontWeight = FontWeight.SemiBold),
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
        when (PlanCard.optionRows(question.options)) {
            PlanCard.OptionRows.Tiles -> PlanCardTiles(
                ChoiceBlock(question.id, question.prompt, question.multi, question.custom, question.options),
                picked,
                answered = recorded != null,
                enabled = enabled,
                onToggle = { draft.toggle(question, it) },
            )
            PlanCard.OptionRows.List -> question.options.forEach { option ->
                DecisionOptionRow(
                    label = option.label,
                    description = option.description,
                    multi = question.multi,
                    picked = option.label in picked,
                    enabled = enabled,
                    onClick = { draft.toggle(question, option.label) },
                )
            }
        }
        if (question.custom) {
            if (recorded != null) {
                recorded.filter { label -> question.options.none { it.label == label } }
                    .takeIf { it.isNotEmpty() }
                    ?.let { typed ->
                        DecisionOptionRow(PlanCard.joinAnswers(typed), null, question.multi, picked = true, enabled = false, onClick = {})
                    }
            } else if (otherRow) {
                // #EXP-2382: ONE tap row; THE composer types the answer.
                val field = DecisionCard.customField(question.id)
                AnswerFieldRow(
                    text = draft.text(field),
                    placeholder = PlanCard.Copy.CUSTOM,
                    label = "${question.prompt}: ${PlanCard.Copy.CUSTOM}",
                    active = answeringField == field,
                    enabled = enabled,
                    testTag = DecisionCard.TestIds.ANSWER_FIELD,
                    onOpen = { onAnswerField(field) },
                    modifier = Modifier.padding(top = 4.dp),
                )
            }
        }
    }
}

/** THE quiet option row: the leading radio (single; picked = a SOLID dot in
 *  the foreground ring) or checkbox (multi), the label, a muted description;
 *  the picked row fills `$color.muted`. */
@Composable
internal fun DecisionOptionRow(
    label: String,
    description: String?,
    multi: Boolean,
    picked: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val shape = RoundedCornerShape(DecisionCard.Layout.OPTION_ROW_RADIUS.dp)
    val (vertical, horizontal) = DecisionCard.Layout.OPTION_ROW_PADDING
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (picked) DesignTokens.Palette.Muted else Color.Transparent, shape)
            .then(if (enabled) Modifier.clickable(role = if (multi) Role.Checkbox else Role.RadioButton, onClick = onClick) else Modifier)
            .padding(vertical = vertical.dp, horizontal = horizontal.dp)
            .testTag(DecisionCard.TestIds.OPTION),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (multi) {
            Icon(
                if (picked) ExpIcons.uiSelected else ExpIcons.uiUnselected,
                contentDescription = null,
                modifier = Modifier.size(DecisionCard.Layout.RADIO.dp),
                tint = if (picked) MaterialTheme.colorScheme.onSurface else Muted,
            )
        } else {
            DecisionRadio(picked)
        }
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp), color = MaterialTheme.colorScheme.onSurface)
            description?.takeIf { it.isNotBlank() }?.let {
                Text(it, style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal), color = Muted)
            }
        }
    }
}

/** THE radio: a thick ring; picked = the foreground ring around a SOLID dot. */
@Composable
internal fun DecisionRadio(picked: Boolean) {
    val ring = if (picked) MaterialTheme.colorScheme.onSurface else Muted
    Box(
        Modifier
            .size(DecisionCard.Layout.RADIO.dp)
            .border(1.5.dp, ring, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        if (picked) {
            Box(
                Modifier
                    .size(DecisionCard.Layout.RADIO_DOT.dp)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.onSurface),
            )
        }
    }
}

/** Review (plans, last): the question rows (a press jumps to its page), then
 *  the notes Textarea; closed = the decision label + the feedback. */
@Composable
private fun DecisionReview(
    model: DecisionModel,
    draft: DecisionDraft,
    onJump: (Int) -> Unit,
    large: Boolean,
    answeringField: String? = null,
    onNotes: () -> Unit,
) {
    val answers = if (model.answered) model.recorded else draft.answers(model)
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            DecisionCard.Copy.REVIEW,
            style = MaterialTheme.typography.bodyMedium.copy(fontSize = if (large) 20.sp else 14.sp, fontWeight = FontWeight.SemiBold),
            color = MaterialTheme.colorScheme.onSurface,
        )
        val rows = DecisionCard.reviewRows(model.pages, answers)
        if (rows.isNotEmpty()) {
            Column {
                rows.forEach { row ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(DecisionCard.Layout.OPTION_ROW_RADIUS.dp))
                            .clickable(role = Role.Button) { onJump(row.step) }
                            .padding(vertical = 6.dp, horizontal = 4.dp)
                            .testTag(DecisionCard.TestIds.REVIEW_ROW),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Icon(
                            if (row.answer != null) ExpIcons.uiCheck else ExpIcons.uiMinus,
                            contentDescription = null,
                            modifier = Modifier.size(14.dp),
                            tint = if (row.answer != null) MaterialTheme.colorScheme.onSurface else Muted,
                        )
                        Column(Modifier.weight(1f)) {
                            Text(
                                row.prompt,
                                style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp),
                                color = MaterialTheme.colorScheme.onSurface,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                row.answer ?: DecisionCard.Copy.NOT_ANSWERED,
                                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                                color = Muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
        val plan = model.plan
        if (model.answered && plan != null) {
            Text(
                AskDock.planDecisionLabel(plan.decision!!, plan.fresh),
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Medium),
                color = MaterialTheme.colorScheme.onSurface,
            )
            plan.feedback?.let {
                Text(PlanCard.Copy.feedbackLine(it), style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Normal), color = Muted)
            }
        } else {
            Text(
                DecisionCard.Copy.NOTES,
                style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp, fontWeight = FontWeight.SemiBold),
                color = MaterialTheme.colorScheme.onSurface,
            )
            // #EXP-2382: ONE tap row; THE composer types the notes.
            AnswerFieldRow(
                text = draft.notes,
                placeholder = DecisionCard.Copy.NOTES_PLACEHOLDER,
                label = DecisionCard.Copy.NOTES,
                active = answeringField == DecisionCard.NOTES_FIELD,
                enabled = true,
                testTag = DecisionCard.TestIds.NOTES,
                onOpen = onNotes,
            )
        }
    }
}

/** #EXP-2324: between the body and the footer: a waiting card's strip (its
 *  X renumbers every field), a closed card's `answerAttachments`. */
@Composable
internal fun DecisionAttachments(model: DecisionModel, draft: DecisionDraft) {
    if (model.answered) {
        AnswerAttachmentsView(model.plan?.answerAttachments ?: model.question?.answerAttachments.orEmpty())
    } else {
        DecisionAttachmentStrip(draft, enabled = true)
    }
}

/** THE page dots: `pageDot` circles, the current one a `pageDotCurrent`
 *  capsule in the foreground; a press jumps. */
@Composable
internal fun DecisionDots(steps: Int, step: Int, onStep: (Int) -> Unit, modifier: Modifier = Modifier) {
    if (steps <= 1) return
    Row(
        modifier.testTag(DecisionCard.TestIds.DOTS),
        horizontalArrangement = Arrangement.spacedBy(DecisionCard.Layout.PAGE_DOT_GAP.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        repeat(steps) { index ->
            val current = index == step
            Box(
                Modifier
                    .clip(CircleShape)
                    .clickable { onStep(index) }
                    .padding(vertical = 6.dp),
            ) {
                Box(
                    Modifier
                        .height(DecisionCard.Layout.PAGE_DOT.dp)
                        .width(if (current) DecisionCard.Layout.PAGE_DOT_CURRENT.dp else DecisionCard.Layout.PAGE_DOT.dp)
                        .clip(CircleShape)
                        .background(if (current) MaterialTheme.colorScheme.onSurface else DesignTokens.Palette.Input),
                )
            }
        }
    }
}

/**
 * THE decision of one card (its footer's and, #EXP-2382, THE answering
 * composer's Send): the answer state, the strip's upload first (the
 * composer's session route), then THE answer path with its ids; a failed
 * upload = the answer's failure toast, the card as it was.
 */
@Stable
internal class DecisionDecider(
    model: DecisionModel,
    draft: DecisionDraft,
    actions: DecisionActions,
    surfaceHandle: CardSurfaceHandle?,
    private val scope: kotlinx.coroutines.CoroutineScope,
    private val context: android.content.Context,
) {
    internal var model by mutableStateOf(model)
    internal var draft by mutableStateOf(draft)
    internal var actions by mutableStateOf(actions)
    internal var surfaceHandle: CardSurfaceHandle? = surfaceHandle
    internal var toaster: Toaster? = null
    internal var onDecided: () -> Unit = {}
    var state by mutableStateOf<AnswerState?>(null)

    val locked: Boolean get() = state.locksCard()
    val live: Boolean get() = !model.answered && !locked

    private val settle: (Boolean) -> Unit = { ok ->
        state = if (ok) AnswerState.Acked else null
        if (ok) {
            this.draft.attachments.clear()
            DecisionAnswerMode.leave(this.model.row.id)
            onDecided()
        }
    }

    private fun decide(thing: String, send: (attachmentIds: List<String>?) -> Unit) {
        val sessionId = model.plan?.sessionId ?: model.question?.sessionId
        state = AnswerState.Sending
        if (draft.attachments.isEmpty() || sessionId == null) {
            send(null)
            return
        }
        scope.launch {
            draft.uploadAttachments(context, sessionId, thing)
                .onSuccess { ids -> send(ids) }
                .onFailure { failure ->
                    state = null
                    toaster?.error(failure.message ?: "Couldn't answer the $thing")
                }
        }
    }

    /** A question card's answer now (its page's picks + typed text). */
    val questionLabels: List<String> get() = model.pages.firstOrNull()?.question?.let { draft.answerOf(it) }.orEmpty()

    /** Send answer is possible (a question card: picks or text, unlocked). */
    val canAnswer: Boolean get() {
        val question = model.question ?: return false
        val issue = PlanCard.answerIssue(
            PlanCard.Card.Question(question.options.map { it.label }, question.multi, question.custom),
            PlanCard.Input(answers = questionLabels),
        )
        return live && issue == null
    }

    fun answerQuestion() {
        val question = model.question ?: return
        if (!canAnswer) return
        val labels = questionLabels
        decide("question") { ids ->
            actions.onAnswer(question.id, AskAnswer(PlanCard.joinAnswers(labels), labels, surfaceHandle?.snapshot(), ids), settle)
        }
    }

    fun requestChanges() {
        val plan = model.plan ?: return
        decide("plan") { ids ->
            actions.onDecidePlan(
                plan.id,
                PlanAnswer(
                    approved = false,
                    fresh = false,
                    feedback = draft.notes.trim().takeIf { it.isNotEmpty() },
                    answers = draft.answers(model).filterValues { it.isNotEmpty() }.takeIf { it.isNotEmpty() },
                    surfaceData = surfaceHandle?.snapshot(),
                    attachmentIds = ids,
                ),
                settle,
            )
        }
    }

    fun approve(fresh: Boolean) {
        val plan = model.plan ?: return
        val answers = draft.answers(model)
        decide("plan") { ids ->
            actions.onDecidePlan(
                plan.id,
                PlanAnswer(
                    approved = true,
                    fresh = fresh,
                    feedback = draft.notes.trim().takeIf { it.isNotEmpty() },
                    answers = answers.filterValues { it.isNotEmpty() }.takeIf { it.isNotEmpty() },
                    surfaceData = surfaceHandle?.snapshot(),
                    attachmentIds = ids,
                ),
                settle,
            )
        }
    }

    fun dismiss() {
        val dismiss = actions.onDismiss ?: return
        state = AnswerState.Sending
        dismiss(model.row.id, settle)
    }
}

@Composable
internal fun rememberDecisionDecider(
    model: DecisionModel,
    draft: DecisionDraft,
    actions: DecisionActions,
    surfaceHandle: CardSurfaceHandle?,
    onDecided: () -> Unit = {},
): DecisionDecider {
    val context = androidx.compose.ui.platform.LocalContext.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val toaster = LocalOverlayToaster.current
    val decider = remember(model.row.id) { DecisionDecider(model, draft, actions, surfaceHandle, scope, context) }
    decider.model = model
    decider.draft = draft
    decider.actions = actions
    decider.surfaceHandle = surfaceHandle
    decider.toaster = toaster
    decider.onDecided = onDecided
    return decider
}

/** The footer ([DecisionCard.footer]): Back + the secondary (ghost) · the
 *  dots · the primary (Next, Approve with its fresh menu, Send answer). */
@Composable
internal fun DecisionFooterRow(
    model: DecisionModel,
    draft: DecisionDraft,
    actions: DecisionActions,
    step: Int,
    onStep: (Int) -> Unit,
    surfaceHandle: CardSurfaceHandle? = null,
    onDecided: () -> Unit = {},
    decider: DecisionDecider = rememberDecisionDecider(model, draft, actions, surfaceHandle, onDecided),
) {
    val locked = decider.locked
    val live = decider.live
    val steps = model.steps.size
    val at = step.coerceIn(0, (steps - 1).coerceAtLeast(0))
    val footer = DecisionCard.footer(model.kind, at, steps)
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (footer.back) {
                CardButton(
                    label = DecisionCard.Copy.BACK,
                    enabled = true,
                    look = CardButtonLook.Ghost,
                    modifier = Modifier.testTag(DecisionCard.TestIds.BACK),
                    onClick = { onStep(at - 1) },
                )
            }
            if (live) when (footer.secondary) {
                DecisionCard.Secondary.RequestChanges -> CardButton(
                    label = DecisionCard.Copy.REQUEST_CHANGES,
                    enabled = true,
                    look = CardButtonLook.Ghost,
                    modifier = Modifier.testTag(DecisionCard.TestIds.REQUEST_CHANGES),
                    onClick = { decider.requestChanges() },
                )
                DecisionCard.Secondary.Dismiss -> if (actions.onDismiss != null) {
                    CardButton(
                        label = DecisionCard.Copy.DISMISS,
                        enabled = true,
                        look = CardButtonLook.Ghost,
                        modifier = Modifier.testTag(DecisionCard.TestIds.DISMISS),
                        onClick = { decider.dismiss() },
                    )
                }
                null -> Unit
            }
        }
        // #EXP-2333: a phone's Review row needs the room (no dots; the
        // counter says where), so the primary keeps its own width and the
        // secondary never wraps.
        val dots = DecisionCard.footerDots(model.kind, at, steps, phone = true)
        if (dots) DecisionDots(steps, at, onStep)
        Row(if (dots) Modifier.weight(1f) else Modifier, horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
            when {
                locked -> AnsweringLine()
                footer.primary == DecisionCard.Primary.Next -> CardButton(
                    label = DecisionCard.Copy.NEXT,
                    enabled = true,
                    modifier = Modifier.testTag(DecisionCard.TestIds.NEXT),
                    onClick = { onStep(at + 1) },
                )
                model.answered -> Unit
                footer.primary == DecisionCard.Primary.Approve -> {
                    if (model.plan == null) return@Row
                    val issue = PlanCard.answerIssue(
                        PlanCard.Card.Plan(model.questions),
                        PlanCard.Input(decision = "approved", planAnswers = draft.answers(model)),
                    )
                    ApproveSplitButton(
                        approve = AskDock.PLAN_OPTIONS.first { it.key == "approve" },
                        fresh = AskDock.PLAN_OPTIONS.firstOrNull { it.key == "approve-fresh" },
                        enabled = issue == null,
                        approveLabel = DecisionCard.Copy.APPROVE,
                        freshLabel = DecisionCard.Copy.APPROVE_FRESH,
                        testTag = DecisionCard.TestIds.APPROVE,
                        onDecide = { option -> if (live && issue == null) decider.approve(option.fresh) },
                    )
                }
                else -> CardButton(
                    label = DecisionCard.Copy.ANSWER,
                    enabled = decider.canAnswer,
                    modifier = Modifier.testTag(DecisionCard.TestIds.ANSWER),
                    onClick = { decider.answerQuestion() },
                )
            }
        }
    }
}

/** The band's view state: the front ask and the folded ones (host view
 *  state, never synced); a newly arriving ask comes in front, unfolded. */
@Stable
class DecisionBandState {
    var front by mutableStateOf<String?>(null)
    val folded = mutableStateListOf<String>()
    internal val seen = HashSet<String>()

    /** A target (Needs you, a push, the inbox): THAT card in front, unfolded. */
    fun bringToFront(id: String) {
        front = id
        folded.remove(id)
    }
}

/**
 * THE Dock band with its decision card ×Android (dock.json #EXP-2293): the
 * front ask drawn OPEN right above the composer, the other asks folded
 * DockCards in the pile with the host's other [sources]; pressing a folded
 * ask makes it the front card, unfolded (never a sheet). [focus] = a target
 * card id to bring in front.
 */
@Composable
fun DecisionDock(
    asks: List<DecisionAsk>,
    sources: List<Dock.Source>,
    actions: DecisionActions,
    modifier: Modifier = Modifier,
    state: DecisionBandState = remember { DecisionBandState() },
    action: (@Composable (Dock.Row) -> Unit)? = null,
    initialExpanded: Boolean = false,
    initialOpenId: String? = null,
    sheet: @Composable ColumnScope.(row: Dock.Row, scope: DockSheetScope, close: () -> Unit) -> Unit,
) {
    val ids = asks.map { it.id }
    LaunchedEffect(ids) {
        val fresh = ids.filter { it !in state.seen }
        if (fresh.isNotEmpty() && state.seen.isNotEmpty()) {
            state.front = null
            state.folded.removeAll(fresh)
        }
        state.seen += ids
    }
    // #EXP-2382: the card THE composer answers is the open front card.
    val answeringId = DecisionAnswerMode.target?.rowId?.takeIf { id -> asks.any { it.id == id } }
    val front = asks.firstOrNull { it.id == answeringId } ?: asks.firstOrNull { it.id == state.front } ?: asks.lastOrNull()
    val open = front?.takeIf { it.id !in state.folded || it.id == answeringId }
    // The other asks fold into the pile (the front one, folded, last).
    val pileAsks = asks.filter { it !== open && it !== front } + listOfNotNull(front?.takeIf { it !== open })
    val rows = Dock.dockRows(sources) + pileAsks.map(::foldedRow)
    val askIds = asks.map { it.id }.toSet()
    var openId by remember { mutableStateOf(initialOpenId) }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Dock.STACK.gap.dp)) {
        DockCards(
            rows = rows,
            openId = openId,
            onOpenChange = { id -> if (id != null && id in askIds) state.bringToFront(id) else openId = id },
            action = action,
            initialExpanded = initialExpanded,
            sheet = sheet,
        )
        if (open != null) {
            androidx.compose.runtime.key(open.id) {
                // #EXP-2376: the pile keeps its rows; the card takes the rest.
                DecisionCardView(
                    ask = open,
                    actions = actions,
                    modifier = Modifier.weight(1f, fill = false),
                    onFold = {
                        DecisionAnswerMode.leave(open.id)
                        if (open.id !in state.folded) state.folded += open.id
                    },
                )
            }
        }
    }
}

/** A folded ask as THE one-row DockCard (decision-card.json FOLD): the
 *  muted `Needs you · Plan` label (the host paints the dot), the title, meta =
 *  the counts line. */
fun foldedRow(ask: DecisionAsk): Dock.Row {
    val model = DecisionModel(ask.row)
    val plan = model.kind == DecisionCard.Kind.Plan
    return Dock.Row(
        id = ask.id,
        kind = if (plan) Dock.Kind.Plan else Dock.Kind.Question,
        tint = Dock.Tint.Muted,
        icon = if (plan) Dock.Icons.PLAN else Dock.Icons.QUESTION,
        label = DecisionCard.caption(model.kind, ask.sessionName),
        caption = null,
        meta = DecisionCard.countsLine(model.pages).ifEmpty { null },
        title = model.headline(folded = true).text,
        expandable = true,
        action = null,
    )
}

/** The waiting asks of [rows] (plans without a decision, unanswered
 *  questions, no elicitation), Conversation order. */
fun waitingDecisionAsks(
    rows: List<SessionTree.SessionChatRow>,
    sessionName: (String) -> String? = { null },
): List<DecisionAsk> = rows.mapNotNull { row ->
    when {
        row is SessionTree.SessionChatRow.Plan && row.decision == null -> DecisionAsk(row, sessionName(row.sessionId))
        row is SessionTree.SessionChatRow.Question && !row.answered && row.dismissed != true && row.elicitation == null ->
            DecisionAsk(row, sessionName(row.sessionId))
        else -> null
    }
}
