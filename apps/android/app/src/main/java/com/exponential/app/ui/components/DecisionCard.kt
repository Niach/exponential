package com.exponential.app.ui.components

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.LinearOutSlowInEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.LocalPinnableContainer
import androidx.compose.ui.platform.LocalConfiguration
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
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.AnswerState
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.DecisionCard
import com.exponential.app.domain.Dock
import com.exponential.app.domain.NeedsYou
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
import kotlinx.serialization.json.JsonArray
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
data class DecisionAsk(
    val row: SessionTree.SessionChatRow,
    val sessionName: String? = null,
    /** #EXP-2974: when its message was made (epoch ms); null = unknown, an arrival. */
    val createdAt: Long? = null,
) {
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

/** THE answer path (`sessions.answer`) of a host whose cards go out through
 *  [send] ([thing] = what its failure toast names: question, plan, card). */
fun decisionActions(
    onOpenFull: ((sessionId: String, messageId: String) -> Unit)?,
    send: (input: AnswerInput, thing: String, settled: (Boolean) -> Unit) -> Unit,
): DecisionActions = DecisionActions(
    onAnswer = { messageId, a, settled ->
        send(
            AnswerInput(
                messageId = messageId,
                answer = a.answer,
                answers = a.answers?.let(AnswerInput::questionAnswers),
                surfaceData = a.surfaceData,
                attachmentIds = a.attachmentIds,
                annotations = a.annotations,
            ),
            "question",
            settled,
        )
    },
    onDecidePlan = { messageId, d, settled ->
        send(
            AnswerInput(
                messageId = messageId,
                decision = if (d.approved) "approved" else "rejected",
                fresh = if (d.approved && d.fresh) true else null,
                feedback = d.feedback,
                answers = d.answers?.let(AnswerInput::planAnswers),
                surfaceData = d.surfaceData,
                attachmentIds = d.attachmentIds,
                annotations = d.annotations,
            ),
            "plan",
            settled,
        )
    },
    onDismiss = { messageId, settled -> send(AnswerInput.dismiss(messageId), "card", settled) },
    onOpenFull = onOpenFull,
)

/** #EXP-2779: the card as one entry of THE Needs you list (decision-card.json
 *  IN THE NEEDS YOU LIST): its [age], its [team]'s mark in the status dot's
 *  place (null = the dot), [onOpenChat] = a question's way to the chat that
 *  asked. */
class DecisionListEntry(
    val age: String,
    val team: TeamEntity? = null,
    val onOpenChat: (() -> Unit)? = null,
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

    /** #EXP-2740: the strip's ANNOTATED entries (by [PendingAttachment.key]). */
    val annotated = androidx.compose.runtime.mutableStateMapOf<String, DecisionAnnotation>()

    /** #EXP-2550: answer fields that open already expanded (a specimen's
     *  seeded field holding text); a field otherwise opens on a tap. */
    val expanded = mutableSetOf<String>()

    /** The field a pick or drop lands its marker in (null = none). */
    var target: String? = null

    fun text(field: String): String = fields[field]?.text.orEmpty()

    /** The answer field with the focus (null = none). */
    var focused: String? by mutableStateOf(null)

    /** #EXP-2974: this card is being filled in. */
    val editing: Boolean
        get() = focused != null || attachments.isNotEmpty() || picks.values.any { it.isNotEmpty() } ||
            fields.values.any { it.text.isNotBlank() }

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
 * the open-full and fold glyphs; the title; in THE Needs you [list] its own
 * caption and corner button), ONE step in the body (swipe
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
    /** #EXP-2779: the card as an entry of THE Needs you list. */
    list: DecisionListEntry? = null,
) {
    val model = remember(ask.row) { DecisionModel(ask.row) }
    if (model.plan == null && model.question == null) return
    val draft = remember(ask.id) { DecisionDrafts.of(ask.id) }
    // Saved: a card scrolled out of a list comes back on its step.
    var step by rememberSaveable(ask.id) { mutableIntStateOf(initialStep) }
    val surfaceHandle = remember(ask.id) { CardSurfaceHandle() }
    val maxBody = LocalConfiguration.current.screenHeightDp.dp * DecisionCard.Layout.MAX_BODY_FRACTION.toFloat()
    // #EXP-2324 ATTACH: a file drag over the card = the composer's drop look.
    val attach = rememberDecisionAttach(draft, enabled = !model.answered) { DecisionCard.stepField(model.steps, model.pages, step) }
    val over = attach.drop?.over == true
    val decider = rememberDecisionDecider(model, draft, actions, surfaceHandle)
    // A card in a list stays composed while its answer is on its way, however
    // far it is scrolled (its upload runs in this composition).
    val pinnable = LocalPinnableContainer.current
    DisposableEffect(pinnable, decider.locked) {
        val pin = if (decider.locked) pinnable?.pin() else null
        onDispose { pin?.release() }
    }
    // #EXP-2550 KEYBOARD-SAFE: while one of its answer fields has focus, the
    // card pins its header (the headline down to its first line) and its
    // footer; the body gives way and scrolls the field into view.
    val answerFocus = remember(ask.id) { mutableStateOf<String?>(null) }
    val typing = answerFocus.value != null && !model.answered
    // #EXP-2740: the card's pictures open THE viewer (Annotate while it waits).
    CompositionLocalProvider(LocalAnswerFocus provides answerFocus) { DecisionPictureHost(model, draft, { DecisionCard.stepField(model.steps, model.pages, step) }) {
        Column(
            modifier = modifier
                .fillMaxWidth()
                .composerDropTarget(attach.drop)
                .decisionCardFrame(over),
            verticalArrangement = Arrangement.spacedBy(DecisionCard.Layout.GAP.dp),
        ) {
            DecisionHeader(
                kind = model.kind,
                title = model.title,
                sessionName = ask.sessionName,
                counter = DecisionCard.counter(step, model.steps.size),
                onOpenFull = if (model.plan != null && actions.onOpenFull != null) {
                    { actions.onOpenFull.invoke(model.plan.sessionId, model.plan.id) }
                } else {
                    null
                },
                onFold = onFold,
                list = list,
                firstLineOnly = typing,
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
                decider = decider,
            )
            DecisionAttachments(model, draft)
            DecisionFooterRow(
                model = model,
                draft = draft,
                actions = actions,
                step = step,
                onStep = { step = it },
                surfaceHandle = surfaceHandle,
                decider = decider,
                list = list != null,
            )
        }
    } }
}

/** The header: row 1 = the dot (a listed card: its team's mark), the muted
 *  caption, the counter and glyphs; row 2 = THE open headline (#EXP-2326):
 *  the whole title wrapped (a question's prompt as markdown) in its own
 *  scroll region capped at `maxTitleHeight`, so the body below keeps its
 *  room. */
@Composable
private fun DecisionHeader(
    kind: DecisionCard.Kind,
    title: String,
    sessionName: String?,
    counter: String?,
    onOpenFull: (() -> Unit)?,
    onFold: (() -> Unit)? = null,
    list: DecisionListEntry? = null,
    /** #EXP-2550: an answer field has focus: the headline keeps its first
     *  line (scrolling inside), so the body has the room. */
    firstLineOnly: Boolean = false,
) {
    val caption = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal)
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(DecisionCard.Layout.HEADER_GAP.dp)) {
            if (list?.team != null) {
                CompositionLocalProvider(LocalContentColor provides Muted) {
                    TeamAvatar(
                        list.team.iconUrl,
                        size = NeedsYou.Layout.TEAM_MARK.dp,
                        modifier = Modifier.testTag("team-mark").semantics { contentDescription = list.team.name },
                    )
                }
            } else {
                DecisionStatusDot()
            }
            Row(Modifier.weight(1f)) {
                Text(
                    DecisionCard.caption(kind, sessionName, list = list != null),
                    modifier = Modifier.weight(1f, fill = false),
                    style = caption,
                    color = Muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                // The age never truncates (the name does).
                if (list != null) Text("${DecisionCard.Copy.SEPARATOR}${list.age}", style = caption, color = Muted, maxLines = 1)
            }
            if (counter != null) {
                Text(
                    counter,
                    modifier = Modifier.testTag(DecisionCard.TestIds.COUNTER),
                    style = caption.copy(fontFeatureSettings = "tnum"),
                    color = Muted,
                    maxLines = 1,
                )
            }
            if (kind == DecisionCard.Kind.Question && list?.onOpenChat != null) {
                GhostGlyph(ExpIcons.actionChat, DecisionCard.Copy.OPEN_CHAT, DecisionCard.TestIds.OPEN_CHAT, list.onOpenChat)
            }
            if (kind == DecisionCard.Kind.Plan && onOpenFull != null) {
                GhostGlyph(ExpIcons.uiFullscreen, DecisionCard.Copy.OPEN_FULL, DecisionCard.TestIds.OPEN_FULL, onOpenFull)
            }
            if (onFold != null) GhostGlyph(ExpIcons.uiChevronDown, DecisionCard.Copy.FOLD, DecisionCard.TestIds.FOLD, onFold)
        }
        DecisionHeadline(DecisionCard.decisionHeadline(kind, title, folded = false), firstLineOnly)
    }
}

/** THE card's surface (a file drag over it = the composer's drop look). */
private fun Modifier.decisionCardFrame(over: Boolean = false): Modifier {
    val shape = RoundedCornerShape(DecisionCard.Layout.RADIUS.dp)
    return clip(shape)
        .background(if (over) GlassComposerDefaults.DropFill else GlassTokens.OpaqueCardFill, shape)
        .border(GlassTokens.Hairline, if (over) GlassComposerDefaults.DropStroke else GlassTokens.StrokeCard, shape)
        .padding(DecisionCard.Layout.PADDING.dp)
        .testTag(DecisionCard.TestIds.CARD)
}

/**
 * #EXP-2779 (needs-you.json LIST): a listed card whose message is on its way
 * ([loading]) or unreadable on this install: THE card's surface with what the
 * digest says ([title]) and the footer's Dismiss.
 */
@Composable
fun DecisionCardShell(
    kind: DecisionCard.Kind,
    title: String,
    sessionName: String,
    list: DecisionListEntry,
    loading: Boolean,
    onDismiss: ((settled: (Boolean) -> Unit) -> Unit)?,
    modifier: Modifier = Modifier,
) {
    var sending by remember { mutableStateOf(false) }
    Column(
        modifier.fillMaxWidth().decisionCardFrame(),
        verticalArrangement = Arrangement.spacedBy(DecisionCard.Layout.GAP.dp),
    ) {
        DecisionHeader(kind, title, sessionName, counter = null, onOpenFull = list.onOpenChat, list = list)
        if (loading) SkeletonRows(rows = 2, rowHeight = 24.dp, dot = false)
        if (onDismiss != null) {
            CardButton(
                label = DecisionCard.Copy.DISMISS,
                enabled = !sending,
                look = CardButtonLook.Ghost,
                modifier = Modifier.testTag(DecisionCard.TestIds.DISMISS),
                onClick = {
                    sending = true
                    onDismiss { ok -> if (!ok) sending = false }
                },
            )
        }
    }
}

/** One headline line (the transcript body's line height): the header's
 *  floor while an answer field has focus. */
private val HEADLINE_LINE = DesignTokens.Transcript.BodyLineHeight

/** The open headline's test tag (Android-only; not a contract id). */
internal const val DECISION_HEADLINE_TAG = "decision-card-headline"

/** THE open headline: wrapped, foreground (a plan's title semibold, a
 *  question's markdown regular); scrolls inside past its `maxHeight`. */
@Composable
private fun DecisionHeadline(headline: DecisionCard.Headline, firstLineOnly: Boolean = false) {
    val style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
    val reduce = com.exponential.app.ui.theme.LocalReduceMotion.current
    Box(
        Modifier
            .fillMaxWidth()
            .animateContentSize(if (reduce) snap() else tween(DecisionCard.Layout.FIELD_EXPAND_MS, easing = LinearOutSlowInEasing))
            .then(
                when {
                    firstLineOnly -> Modifier.heightIn(max = HEADLINE_LINE.dp)
                    else -> headline.maxHeight?.let { Modifier.heightIn(max = it.dp) } ?: Modifier
                },
            )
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
    /** #EXP-2324: the card's attach host (its drop target, the fields'
     *  paperclips). */
    attach: DecisionAttach? = null,
    /** #EXP-2550: the card's decision (an answer field's Mod+Enter). */
    decider: DecisionDecider? = null,
    /** #EXP-2667: the plan page draws a page's question in its pinned
     *  footer ([DecisionStepQuestion]), never in the step. */
    questionInFooter: Boolean = false,
) {
    val count = model.steps.size.coerceAtLeast(1)
    val primary: (Int) -> (() -> Unit)? = { index -> decider?.let { d -> { d.primary(index, onStep) } } }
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
                DecisionReview(model, draft, onJump = onStep, large = large, attach = attach, onPrimary = primary(index))
            } else {
                DecisionPageBody(
                    model = model,
                    page = model.pages[at.index],
                    first = at.index == 0,
                    draft = draft,
                    large = large,
                    surfaceHandle = surfaceHandle,
                    attach = attach,
                    onPrimary = primary(index),
                    withQuestion = !questionInFooter,
                )
            }
        }
    }
}

/** #EXP-2667: the step's question alone (the plan page's pinned footer);
 *  nothing on Review or a page without one. */
@Composable
internal fun DecisionStepQuestion(
    model: DecisionModel,
    draft: DecisionDraft,
    step: Int,
    onStep: (Int) -> Unit,
    attach: DecisionAttach? = null,
    decider: DecisionDecider? = null,
) {
    val at = model.steps.getOrNull(step) ?: return
    if (at.kind == DecisionCard.StepKind.Review) return
    val question = model.pages.getOrNull(at.index)?.question ?: return
    DecisionQuestion(
        question = question,
        showPrompt = true,
        draft = draft,
        recorded = if (model.answered) model.recorded[question.id].orEmpty() else null,
        enabled = !model.answered,
        attach = attach,
        onPrimary = decider?.let { d -> { d.primary(step, onStep) } },
    )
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
    attach: DecisionAttach?,
    onPrimary: (() -> Unit)?,
    withQuestion: Boolean = true,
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
        page.question?.takeIf { withQuestion }?.let { question ->
            DecisionQuestion(
                question = question,
                showPrompt = question.prompt.trim() != model.title || large,
                draft = draft,
                recorded = if (model.answered) model.recorded[question.id].orEmpty() else null,
                enabled = live,
                attach = attach,
                onPrimary = onPrimary,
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
    attach: DecisionAttach? = null,
    onPrimary: (() -> Unit)? = null,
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
            } else {
                // #EXP-2550: THE inline answer field (grows in place).
                AnswerField(
                    draft = draft,
                    field = DecisionCard.customField(question.id),
                    placeholder = PlanCard.Copy.CUSTOM,
                    label = "${question.prompt}: ${PlanCard.Copy.CUSTOM}",
                    enabled = enabled,
                    testTag = DecisionCard.TestIds.ANSWER_FIELD,
                    modifier = Modifier.padding(top = 4.dp),
                    attach = attach,
                    onPrimary = onPrimary,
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
    attach: DecisionAttach? = null,
    onPrimary: (() -> Unit)? = null,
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
            // #EXP-2550: THE inline answer field (grows in place).
            AnswerField(
                draft = draft,
                field = DecisionCard.NOTES_FIELD,
                placeholder = DecisionCard.Copy.NOTES_PLACEHOLDER,
                label = DecisionCard.Copy.NOTES,
                enabled = true,
                testTag = DecisionCard.TestIds.NOTES,
                attach = attach,
                onPrimary = onPrimary,
            )
        }
    }
}

/** #EXP-2324: between the body and the footer: a waiting card's strip (its
 *  X renumbers every field), a closed card's `answerAttachments`. */
@Composable
internal fun DecisionAttachments(model: DecisionModel, draft: DecisionDraft) {
    if (model.answered) {
        AnswerAttachmentsView(
            model.plan?.answerAttachments ?: model.question?.answerAttachments.orEmpty(),
            annotations = model.plan?.answerAnnotations ?: model.question?.answerAnnotations.orEmpty(),
        )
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
 * THE decision of one card (its footer's and its answer fields' Mod+Enter): the answer state, the strip's upload first (the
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
    /** #EXP-2782: the card's screen's server (null = the default). */
    private val accountId: String? = null,
) {
    internal var model by mutableStateOf(model)
    internal var draft by mutableStateOf(draft)
    internal var actions by mutableStateOf(actions)
    internal var surfaceHandle: CardSurfaceHandle? = surfaceHandle
    internal var toaster: Toaster? = null
    internal var onDecided: () -> Unit = {}
    var state by mutableStateOf<AnswerState?>(null)

    /** #EXP-2937: an answer of this card waits on this phone, or was just sent. */
    internal var kept by mutableStateOf(false)

    val locked: Boolean get() = state.locksCard() || kept
    val live: Boolean get() = !model.answered && !locked

    private val settle: (Boolean) -> Unit = { ok ->
        state = if (ok) AnswerState.Acked else null
        if (ok) {
            this.draft.attachments.clear()
            this.draft.annotated.clear()
            onDecided()
        }
    }

    private fun decide(thing: String, send: (attachmentIds: List<String>?, annotations: JsonArray?) -> Unit) {
        val sessionId = model.plan?.sessionId ?: model.question?.sessionId
        state = AnswerState.Sending
        if (draft.attachments.isEmpty() || sessionId == null) {
            send(null, null)
            return
        }
        scope.launch {
            draft.uploadAttachments(context, sessionId, thing, accountId)
                // #EXP-2740: the drawings name their uploaded PNGs.
                .onSuccess { ids -> send(ids, draft.annotationsJson()) }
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

    /** Approve's blocker (a required question unanswered), null = none. */
    val approveIssue: PlanCard.AnswerIssue? get() = PlanCard.answerIssue(
        PlanCard.Card.Plan(model.questions),
        PlanCard.Input(decision = "approved", planAnswers = draft.answers(model)),
    )

    /** #EXP-2550: an answer field's Mod+Enter = [step]'s primary: Next, Approve
     *  when enabled, Send answer when it can. */
    fun primary(step: Int, onStep: (Int) -> Unit) {
        val steps = model.steps.size
        val at = step.coerceIn(0, (steps - 1).coerceAtLeast(0))
        when (DecisionCard.footer(model.kind, at, steps).primary) {
            DecisionCard.Primary.Next -> onStep(at + 1)
            DecisionCard.Primary.Approve -> if (live && model.plan != null && approveIssue == null) approve(false)
            DecisionCard.Primary.Answer -> answerQuestion()
        }
    }

    fun answerQuestion() {
        val question = model.question ?: return
        if (!canAnswer) return
        val labels = questionLabels
        decide("question") { ids, annotations ->
            actions.onAnswer(question.id, AskAnswer(PlanCard.joinAnswers(labels), labels, surfaceHandle?.snapshot(), ids, annotations), settle)
        }
    }

    fun requestChanges() {
        val plan = model.plan ?: return
        decide("plan") { ids, annotations ->
            actions.onDecidePlan(
                plan.id,
                PlanAnswer(
                    approved = false,
                    fresh = false,
                    feedback = draft.notes.trim().takeIf { it.isNotEmpty() },
                    answers = draft.answers(model).filterValues { it.isNotEmpty() }.takeIf { it.isNotEmpty() },
                    surfaceData = surfaceHandle?.snapshot(),
                    attachmentIds = ids,
                    annotations = annotations,
                ),
                settle,
            )
        }
    }

    fun approve(fresh: Boolean) {
        val plan = model.plan ?: return
        val answers = draft.answers(model)
        decide("plan") { ids, annotations ->
            actions.onDecidePlan(
                plan.id,
                PlanAnswer(
                    approved = true,
                    fresh = fresh,
                    feedback = draft.notes.trim().takeIf { it.isNotEmpty() },
                    answers = answers.filterValues { it.isNotEmpty() }.takeIf { it.isNotEmpty() },
                    surfaceData = surfaceHandle?.snapshot(),
                    attachmentIds = ids,
                    annotations = annotations,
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
    val screenAccount = com.exponential.app.data.auth.LocalScreenAccount.current
    val decider = remember(model.row.id, screenAccount) { DecisionDecider(model, draft, actions, surfaceHandle, scope, context, screenAccount) }
    decider.model = model
    decider.draft = draft
    decider.actions = actions
    decider.surfaceHandle = surfaceHandle
    decider.toaster = toaster
    decider.kept = model.row.id in com.exponential.app.data.outbox.LocalAnsweringCards.current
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
    /** #EXP-2779: in THE Needs you list. */
    list: Boolean = false,
) {
    val locked = decider.locked
    val live = decider.live
    val steps = model.steps.size
    val at = step.coerceIn(0, (steps - 1).coerceAtLeast(0))
    val footer = DecisionCard.footer(model.kind, at, steps, list)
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
                    val issue = decider.approveIssue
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

/** #EXP-2974 (chats.json FOLLOW): whether the transcript over this band follows
 *  its tail; false = the reader is further up. */
val LocalTranscriptFollowing = androidx.compose.runtime.compositionLocalOf { true }

/** The band's view state (host view state, never synced): the front ask, the
 *  folded ones and, #EXP-2974, the asks that arrived while the reader was
 *  further up ([collected]: THE collected row). */
@Stable
class DecisionBandState(private val openedAt: Long = System.currentTimeMillis()) {
    var front by mutableStateOf<String?>(null)
        private set
    var collected by mutableStateOf<List<String>>(emptyList())
        private set
    val folded = mutableStateListOf<String>()
    private var previous: List<String> = emptyList()
    private var asks: List<DecisionCard.ArrivingAsk> = emptyList()
    private var following = true

    private fun arrive(open: String? = null, review: Boolean = false): DecisionCard.Arrivals {
        val shown = front ?: asks.lastOrNull { it.id !in collected }?.id
        return DecisionCard.decisionArrivals(
            asks = asks,
            openedAt = openedAt,
            previous = previous,
            collected = collected,
            front = front,
            following = following,
            editing = shown != null && following && collected.isNotEmpty() && DecisionDrafts.of(shown).editing,
            open = open,
            review = review,
        )
    }

    private fun take(next: DecisionCard.Arrivals) {
        front = next.front
        collected = next.collected
    }

    /** What the band draws for [asks] now; [commit] it once drawn. */
    internal fun settle(asks: List<DecisionAsk>, following: Boolean): DecisionCard.Arrivals {
        this.asks = asks.map { DecisionCard.ArrivingAsk(it.id, it.createdAt ?: openedAt) }
        this.following = following
        return arrive()
    }

    internal fun commit(settled: DecisionCard.Arrivals) {
        take(settled)
        previous = asks.map { it.id }
    }

    /** A target (Needs you, a push, the inbox) or a press: THAT card in front, unfolded. */
    fun bringToFront(id: String) {
        val next = arrive(open = id)
        take(if (next.front == id) next else next.copy(front = id))
        folded.remove(id)
    }

    /** The collected row was pressed: its newest ask in front, the row gone. */
    fun review() {
        take(arrive(review = true))
        front?.let(folded::remove)
    }

    companion object {
        /** The band outlives a rotation like the reader's place does. */
        val Saver = androidx.compose.runtime.saveable.listSaver<DecisionBandState, Any?>(
            save = { listOf(it.openedAt, it.front, ArrayList(it.collected), ArrayList(it.folded), ArrayList(it.previous)) },
            restore = { saved ->
                @Suppress("UNCHECKED_CAST")
                DecisionBandState(saved[0] as Long).apply {
                    front = saved[1] as String?
                    collected = saved[2] as List<String>
                    folded += saved[3] as List<String>
                    previous = saved[4] as List<String>
                }
            },
        )
    }
}

@Composable
fun rememberDecisionBandState(): DecisionBandState =
    rememberSaveable(saver = DecisionBandState.Saver) { DecisionBandState() }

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
    state: DecisionBandState = rememberDecisionBandState(),
    action: (@Composable (Dock.Row) -> Unit)? = null,
    initialExpanded: Boolean = false,
    initialOpenId: String? = null,
    sheet: @Composable ColumnScope.(row: Dock.Row, scope: DockSheetScope, close: () -> Unit) -> Unit,
) {
    // #EXP-2974 (decision-card.json ARRIVALS WHILE READING): settled while
    // composing, so an ask that arrives while reading never paints open first.
    val settled = state.settle(asks, LocalTranscriptFollowing.current)
    androidx.compose.runtime.SideEffect { state.commit(settled) }
    val front = asks.firstOrNull { it.id == settled.front } ?: asks.lastOrNull { it.id !in settled.collected }
    val open = front?.takeIf { it.id !in state.folded }
    // The other asks fold into the pile (the front one, folded, last).
    val pileAsks = asks.filter { it !== open && it !== front && it.id !in settled.collected } + listOfNotNull(front?.takeIf { it !== open })
    val rows = Dock.dockRows(sources) + pileAsks.map(::foldedRow) +
        listOfNotNull(collectedDockRow(asks.filter { it.id in settled.collected }))
    val askIds = asks.map { it.id }.toSet()
    var openId by remember { mutableStateOf(initialOpenId) }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Dock.STACK.gap.dp)) {
        DockCards(
            rows = rows,
            openId = openId,
            onOpenChange = { id -> if (id != null && id in askIds) state.bringToFront(id) else openId = id },
            action = { row -> if (row.id == COLLECTED_ROW_ID) CollectedReviewButton(state::review) else action?.invoke(row) },
            onPress = { row -> (row.id == COLLECTED_ROW_ID).also { if (it) state.review() } },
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
                    onFold = { if (open.id !in state.folded) state.folded += open.id },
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

/** #EXP-2974: THE collected row's id in the pile. */
const val COLLECTED_ROW_ID = "banner:collected"

/** #EXP-2974: the asks that arrived while reading as ONE DockCard (null = none). */
fun collectedDockRow(asks: List<DecisionAsk>): Dock.Row? {
    val words = DecisionCard.collectedRow(asks.map { ask -> DecisionModel(ask.row).let { it.kind to it.title } }) ?: return null
    return Dock.Row(
        id = COLLECTED_ROW_ID,
        kind = Dock.Kind.Banner,
        tint = Dock.Tint.Warning,
        icon = words.icon,
        label = words.label,
        caption = null,
        meta = null,
        title = words.title,
        expandable = false,
        action = DecisionCard.Copy.REVIEW,
    )
}

/** The collected row's action. */
@Composable
fun CollectedReviewButton(onReview: () -> Unit) {
    GlassPill(
        DecisionCard.Copy.REVIEW,
        onClick = onReview,
        size = PillSize.Sm,
        mode = PillMode.Action,
        modifier = Modifier.testTag(DecisionCard.TestIds.COLLECTED),
    )
}

/** The waiting asks of [rows] (plans without a decision, unanswered
 *  questions, no elicitation), Conversation order. */
fun waitingDecisionAsks(
    rows: List<SessionTree.SessionChatRow>,
    sessionName: (String) -> String? = { null },
    createdAt: (String) -> Long? = { null },
): List<DecisionAsk> = rows.mapNotNull { row ->
    when {
        row is SessionTree.SessionChatRow.Plan && row.decision == null -> DecisionAsk(row, sessionName(row.sessionId), createdAt(row.id))
        row is SessionTree.SessionChatRow.Question && !row.answered && row.dismissed != true && row.elicitation == null ->
            DecisionAsk(row, sessionName(row.sessionId), createdAt(row.id))
        else -> null
    }
}
