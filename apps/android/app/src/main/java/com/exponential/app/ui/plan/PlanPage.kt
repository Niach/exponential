package com.exponential.app.ui.plan

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import com.exponential.app.ui.components.DecisionStepQuestion
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.saveable.rememberSaveable
import at.exponential.ui.compose.ExponentialSurface
import com.exponential.app.domain.CardSurface
import com.exponential.app.domain.DecisionCard
import com.exponential.app.ui.chat.rememberCardSurfaceModel
import com.exponential.app.ui.components.DecisionActions
import com.exponential.app.ui.components.DecisionAttachments
import com.exponential.app.ui.components.GlassComposerDefaults
import com.exponential.app.ui.components.composerDropTarget
import com.exponential.app.ui.components.rememberDecisionAttach
import com.exponential.app.ui.components.rememberDecisionDecider
import com.exponential.app.ui.components.DecisionDrafts
import com.exponential.app.ui.components.DecisionFooterRow
import com.exponential.app.ui.components.DecisionModel
import com.exponential.app.ui.components.DecisionPager
import com.exponential.app.ui.components.DecisionStatusDot
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import com.exponential.app.ui.components.ImageActionsBox
import com.exponential.app.ui.components.imageBytesForSrc
import com.exponential.app.domain.PlanCard
import com.exponential.app.domain.PlanPage
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.components.CircleIconButton
import com.exponential.app.ui.components.DockSheetScope
import com.exponential.app.ui.components.FloatingBarEdge
import com.exponential.app.ui.components.GlassSheet
import com.exponential.app.ui.components.LocalSpecimenPicture
import com.exponential.app.ui.components.detailHazeSource
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.markdown.LocalInlineCodeStyle
import com.exponential.app.ui.markdown.LocalMarkdownBodyStyle
import com.exponential.app.ui.markdown.LocalMarkdownImageClick
import com.exponential.app.ui.markdown.MarkdownView
import com.exponential.app.ui.markdown.MdStyle
import com.exponential.app.ui.markdown.attachmentIdFromUrl
import com.exponential.app.ui.session.LocalAskCardPlain
import com.exponential.app.ui.session.TranscriptBodyStyle
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis
import com.exponential.app.ui.chat.CardSurfaceHandle
import com.exponential.app.ui.chat.CardSurfaceView
import com.exponential.app.ui.chat.PlanAskCard
import com.exponential.app.ui.chat.ChatPlanDecision
import com.exponential.app.ui.work.PictureViewer
import com.exponential.app.ui.work.PictureViewerItem
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/** What THE plan tab draws: the plan card as THE chat row the questions
 *  answer, [card] raw (its probed picture sizes). */
data class PlanPageState(
    val row: SessionTree.SessionChatRow.Plan,
    val card: JsonObject? = null,
)

/** #EXP-2667: the plan page's pinned footer (the question + the controls). */
internal const val PLAN_FOOTER_TAG = "plan-footer"

/**
 * #EXP-2293 THE PLAN PAGE, phone form (fixtures/plan-page.json; web
 * packages/ui plan-page.tsx, iOS PlanPageScreen.swift): the body is PAGED,
 * the decision card's steps ([DecisionCard.steps] over the card's pages) at
 * full size: the header (the plan's title over the muted counts line, the
 * status dot + `Needs you` leading it while it waits), THE genUI Stepper
 * collapsed (`Step n of m · label`), the page (swipe between steps), the
 * footer (Back · the dots · Next / Request changes · Approve). The questions
 * rail, the floating panel and the document form are gone. A decided plan:
 * every step readable, the options inert, Review shows the decision. The
 * answers in progress are the band card's draft ([DecisionDrafts]). A press
 * on a picture opens THE lightbox over every plan picture.
 */
@Composable
fun PlanPageContent(
    state: PlanPageState,
    onDecidePlan: ChatPlanDecision,
    modifier: Modifier = Modifier,
    /** The header band over the body / the bar under it. */
    topInset: Dp = 0.dp,
    bottomInset: Dp = 0.dp,
    /** The specimen's still: start on this step. */
    initialStep: Int = 0,
) {
    val row = state.row
    val model = remember(row) { DecisionModel(row) }
    val draft = remember(row.id) { DecisionDrafts.of(row.id) }
    var step by rememberSaveable(row.id) { mutableIntStateOf(initialStep) }
    val surfaceHandle = remember(row.id) { CardSurfaceHandle() }
    // THE lightbox: the page groups' loaded pictures, then the pages' inline ones.
    val pictures = remember(model) {
        val inline = PlanPage.pictures(model.pages.mapNotNull { it.text }.joinToString("\n\n"))
        (model.pages.flatMap { it.pictures }.filterNot { it.src.startsWith(PlanCard.UPLOAD_SCHEME) } + inline)
            .distinctBy { it.src }
    }
    var lightbox by remember { mutableStateOf<Int?>(null) }
    val openPicture: (String) -> Unit = { src ->
        lightbox = pictures.indexOfFirst { it.src == src }.coerceAtLeast(0)
    }
    val actions = remember(onDecidePlan) {
        DecisionActions(
            onAnswer = { _, _, settled -> settled(false) },
            onDecidePlan = onDecidePlan,
            onDismiss = null,
            onOpenFull = null,
        )
    }
    val padding = PlanPage.Layout.COLUMN_PADDING_PHONE.dp
    val waiting = row.decision == null
    // #EXP-2324 ATTACH: the page takes a file drag like the band card (the
    // composer's drop look over the page); the draft's strip is shared.
    val attach = rememberDecisionAttach(draft, enabled = waiting) { DecisionCard.stepField(model.steps, model.pages, step) }
    val over = attach.drop?.over == true
    val decider = rememberDecisionDecider(model, draft, actions, surfaceHandle)
    Column(
        modifier
            .fillMaxSize()
            .composerDropTarget(attach.drop)
            .then(
                if (over) {
                    Modifier
                        .background(GlassComposerDefaults.DropFill)
                        .border(GlassTokens.Hairline, GlassComposerDefaults.DropStroke)
                } else {
                    Modifier
                },
            )
            .consumeWindowInsets(PaddingValues(bottom = bottomInset))
            .imePadding()
            .padding(top = topInset + padding, bottom = bottomInset + 12.dp)
            .testTag(PlanPage.TestIds.PAGE),
    ) {
        Column(
            Modifier.weight(1f).fillMaxWidth().padding(horizontal = padding),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    model.title,
                    style = MaterialTheme.typography.titleLarge.copy(
                        fontSize = PlanPage.Layout.TITLE_SIZE.sp,
                        lineHeight = (PlanPage.Layout.TITLE_SIZE * 1.25f).sp,
                        fontWeight = FontWeight.SemiBold,
                    ),
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                val counts = DecisionCard.countsLine(model.pages)
                val line = listOfNotNull(DecisionCard.Copy.NEEDS_YOU.takeIf { waiting }, counts.ifEmpty { null })
                    .joinToString(DecisionCard.Copy.SEPARATOR)
                if (line.isNotEmpty()) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (waiting) DecisionStatusDot()
                        Text(
                            line,
                            style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.Normal),
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                            maxLines = 1,
                        )
                    }
                }
            }
            PlanStepper(model.steps, step)
            CompositionLocalProvider(LocalMarkdownImageClick provides openPicture) {
                DecisionPager(
                    model = model,
                    draft = draft,
                    step = step,
                    onStep = { step = it },
                    maxHeight = Dp.Infinity,
                    modifier = Modifier.weight(1f),
                    large = true,
                    surfaceHandle = surfaceHandle,
                    attach = attach,
                    // #EXP-2550: the answer fields type in place (never the chat).
                    decider = decider,
                    questionInFooter = true,
                )
            }
        }
        // #EXP-2667: THE pinned footer: a hairline across the pane, then the
        // page column's width centred: the step's question (at most
        // `panel.maxHeightFraction` of the screen, scrolling inside), THE
        // attach strip, Back · dots · Next / Approve.
        HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeCard)
        val questionCap = LocalConfiguration.current.screenHeightDp.dp * PlanPage.Panel.MAX_HEIGHT_FRACTION
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = padding, end = padding, top = 12.dp)
                .wrapContentWidth(Alignment.CenterHorizontally)
                .widthIn(max = PlanPage.Layout.COLUMN_MAX_WIDTH.dp)
                .testTag(PLAN_FOOTER_TAG),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            val at = model.steps.getOrNull(step)
            if (at?.kind == DecisionCard.StepKind.Page && model.pages.getOrNull(at.index)?.question != null) {
                Column(Modifier.fillMaxWidth().heightIn(max = questionCap).verticalScroll(rememberScrollState())) {
                    DecisionStepQuestion(model = model, draft = draft, step = step, onStep = { step = it }, attach = attach, decider = decider)
                }
            }
            DecisionAttachments(model, draft)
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
    }
    lightbox?.let { start ->
        PlanLightbox(pictures = pictures, start = start, onDismiss = { lightbox = null })
    }
    BackHandler(enabled = lightbox != null) { lightbox = null }
}

/** THE genUI Stepper (its exponential look), collapsed on phones:
 *  `Step n of m · label`, painted by the eUI core like every surface. */
@Composable
private fun PlanStepper(steps: List<DecisionCard.Step>, step: Int) {
    val root = remember(steps, step) {
        buildJsonObject {
            put("id", "root")
            put("component", "Stepper")
            put(
                "props",
                buildJsonObject {
                    put("steps", JsonArray(steps.map { buildJsonObject { put("label", it.label) } }))
                    put("current", step.coerceIn(0, (steps.size - 1).coerceAtLeast(0)))
                    put("collapse", "always")
                },
            )
        }
    }
    val model = rememberCardSurfaceModel(CardSurface(root, null, "1.0"))
    Box(Modifier.fillMaxWidth().testTag("plan-page-stepper")) {
        if (model != null) ExponentialSurface(model)
    }
}

/** One plan picture fitted (contain) on black; the muted fill while it loads
 *  (a styleguide specimen paints its sample, [LocalSpecimenPicture]).
 *  #EXP-2322 + #EXP-2374: a pending `upload:` picture = THE placeholder tile
 *  (never fetched); a picture whose load FAILS = the same tile with
 *  `copy.pictureFailed: <alt>`, never an empty frame. */
@Composable
internal fun PlanPictureImage(
    src: String,
    modifier: Modifier = Modifier,
    contentScale: ContentScale = ContentScale.Fit,
    alt: String = "",
    onClick: (() -> Unit)? = null,
) {
    if (src.startsWith(PlanCard.UPLOAD_SCHEME)) {
        PlanPictureTile(PlanPage.Copy.picturePending(src.removePrefix(PlanCard.UPLOAD_SCHEME)), modifier)
        return
    }
    var loaded by remember(src) { mutableStateOf(false) }
    var failed by remember(src) { mutableStateOf(false) }
    if (failed) {
        PlanPictureTile(PlanPage.Copy.pictureFailed(alt), modifier)
        return
    }
    // #EXP-1948: a rendered picture's long press = the image menu (the original bytes).
    val context = LocalContext.current
    val bytes = remember(src) { imageBytesForSrc(context, src) }
    ImageActionsBox(bytes = if (loaded) bytes else null, modifier = modifier.background(if (loaded) Color.Black else DesignTokens.Palette.Muted), onClick = onClick) {
        AsyncImage(
            model = LocalSpecimenPicture.current?.invoke(src) ?: src,
            contentDescription = alt.ifBlank { null },
            contentScale = contentScale,
            onSuccess = { loaded = true },
            onError = { failed = true },
            modifier = Modifier.fillMaxSize(),
        )
    }
}

/** THE pending / failed picture tile: the muted fill, the `editor-image`
 *  glyph (muted) over its one line. */
@Composable
internal fun PlanPictureTile(text: String, modifier: Modifier = Modifier) {
    Column(
        modifier.background(DesignTokens.Palette.Muted).padding(horizontal = 12.dp).testTag("plan-picture-tile"),
        verticalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            ExpIcons.editorImage,
            contentDescription = null,
            modifier = Modifier.size(20.dp),
            tint = DesignTokens.Palette.MutedForeground.copy(alpha = 0.6f),
        )
        Text(
            text,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp),
            color = DesignTokens.Palette.MutedForeground,
            textAlign = TextAlign.Center,
        )
    }
}

/** #EXP-2374: a page's picture group on a phone: one picture = one tile at
 *  the mosaic's aspect, several = THE carousel. A tap = [onOpen] (the src). */
@Composable
fun PlanPictureGroup(pictures: List<PlanPage.Picture>, onOpen: (String) -> Unit, modifier: Modifier = Modifier) {
    if (pictures.isEmpty()) return
    if (pictures.size == 1) {
        val picture = pictures.first()
        val shape = RoundedCornerShape(PlanPage.Mosaic.RADIUS.dp)
        PlanPictureImage(
            src = picture.src,
            alt = picture.alt,
            modifier = modifier
                .fillMaxWidth()
                .aspectRatio(PlanPage.Mosaic.ASPECT)
                .clip(shape)
                .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
                .testTag(PlanPage.TestIds.MOSAIC),
            onClick = { onOpen(picture.src) },
        )
    } else {
        PlanPictureCarousel(pictures, PlanPage.Mosaic.ASPECT, onOpen = { onOpen(pictures[it].src) }, modifier = modifier)
    }
}

/**
 * THE phone picture group (eUI Carousel): one slide per picture at the
 * group's aspect, the "i / n" counter top-left, the dots under it, swipe. A
 * tap on a slide = [onOpen] (the lightbox).
 */
@Composable
fun PlanPictureCarousel(pictures: List<PlanPage.Picture>, aspect: Float, onOpen: (Int) -> Unit, modifier: Modifier = Modifier) {
    val pager = rememberPagerState { pictures.size }
    val radius = PlanPage.Mosaic.RADIUS.dp
    val shape = RoundedCornerShape(radius)
    Column(
        modifier.fillMaxWidth().testTag(PlanPage.TestIds.CAROUSEL),
        verticalArrangement = Arrangement.spacedBy(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(aspect)) {
            HorizontalPager(state = pager, pageSpacing = 8.dp, modifier = Modifier.fillMaxSize()) { index ->
                PlanPictureImage(
                    src = pictures[index].src,
                    alt = pictures[index].alt,
                    modifier = Modifier
                        .fillMaxSize()
                        .clip(shape)
                        .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape),
                    onClick = { onOpen(index) },
                )
            }
            Text(
                "${pager.currentPage + 1} / ${pictures.size}",
                style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.SemiBold, fontSize = 11.sp),
                color = Color.White,
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(8.dp)
                    .clip(CircleShape)
                    .background(Color.Black.copy(alpha = 0.55f))
                    .padding(horizontal = 7.dp, vertical = 2.dp)
                    .testTag("plan-carousel-counter"),
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            repeat(pictures.size) { index ->
                Box(
                    Modifier
                        .size(5.dp)
                        .clip(CircleShape)
                        .background(if (index == pager.currentPage) Color.White else Color.White.copy(alpha = 0.3f)),
                )
            }
        }
    }
}

/**
 * THE outline (eUI `Outline`): the caption, one row per section (the title
 * one line, a muted `· n` with pictures; the active row = the accent
 * background + the leading bar), then a separator and the questions row,
 * which scrolls nothing (the panel already shows them).
 */
@Composable
fun PlanOutlineList(
    sections: List<PlanPage.Section>,
    active: String?,
    questions: Int,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val rowHeight = PlanPage.Layout.OUTLINE_ROW_HEIGHT.dp
    val secondary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary)
    val tertiary = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)
    val rowShape = RoundedCornerShape(GlassTokens.RowRadius)
    Column(modifier.fillMaxWidth().testTag(PlanPage.TestIds.OUTLINE), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(
            PlanPage.Copy.OUTLINE.uppercase(),
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 10.sp, fontWeight = FontWeight.Medium, letterSpacing = 0.6.sp),
            color = tertiary,
            modifier = Modifier.padding(start = 10.dp, end = 10.dp, bottom = 6.dp),
        )
        sections.forEach { section ->
            val on = section.id == active
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(rowHeight)
                    .clip(rowShape)
                    .background(if (on) GlassTokens.RowFillActive else Color.Transparent)
                    .clickable { onSelect(section.id) }
                    .testTag(PlanPage.TestIds.OUTLINE_ROW),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier
                        .width(PlanPage.Layout.OUTLINE_ACTIVE_BAR.dp)
                        .height(rowHeight - 12.dp)
                        .background(if (on) MaterialTheme.colorScheme.onSurface else Color.Transparent),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    section.title,
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (on) MaterialTheme.colorScheme.onSurface else secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (section.pictures > 0) {
                    Text(" · ${section.pictures}", style = MaterialTheme.typography.bodyMedium, color = tertiary, maxLines = 1)
                }
                Spacer(Modifier.width(10.dp))
            }
        }
        if (questions > 0) {
            HorizontalDivider(
                thickness = GlassTokens.Hairline,
                color = GlassTokens.StrokeCard,
                modifier = Modifier.padding(vertical = 6.dp),
            )
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(rowHeight)
                    .padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(PlanPage.Copy.QUESTIONS, style = MaterialTheme.typography.bodyMedium, color = secondary)
                Text(" · $questions", style = MaterialTheme.typography.bodyMedium, color = tertiary)
            }
        }
    }
}

/** THE lightbox: every plan picture in document order in THE picture
 *  viewer (EXP-1586): zoomable, `‹ i / n ›`; the close glyph or Back closes. */
@Composable
private fun PlanLightbox(pictures: List<PlanPage.Picture>, start: Int, onDismiss: () -> Unit) {
    val items = remember(pictures) {
        pictures.map { PictureViewerItem(id = attachmentIdFromUrl(it.src) ?: it.src, src = it.src, label = it.alt) }
    }
    PictureViewer(items = items, start = start, onClose = onDismiss)
}
