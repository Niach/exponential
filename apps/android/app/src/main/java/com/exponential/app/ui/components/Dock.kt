package com.exponential.app.ui.components

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLifecycleOwner
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import com.exponential.app.domain.Dock
import com.exponential.app.domain.PlanPage
import com.exponential.app.domain.perfTraceBegin
import com.exponential.app.domain.perfTraceEnd
import com.exponential.app.domain.ToastStack
import com.exponential.app.ui.components.picker.InlinePickerSlot
import com.exponential.app.ui.components.picker.InlinePickerSlotRows
import com.exponential.app.ui.components.picker.LocalInlinePickerSlot
import com.exponential.app.ui.components.picker.LocalPickerPresentation
import com.exponential.app.ui.components.picker.PickerPresentation
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.LocalReduceMotion
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis

// N-12: THE Dock ×Android (fixtures/dock.json ×4; web packages/ui dock.tsx,
// desktop dock.rs, iOS Dock.swift): the DockCards (a waiting plan or
// question, THE Queue, the queued messages, the suggested tasks, a status banner) piled like the
// toasts ([ToastStack.stackLayout] with [Dock.STACK], anchored at the
// bottom: the front card last, the older ones peeking out above it, `visible`
// at most; a tap fans them `gap` apart, the next tap opens a card) over THE
// composer, which never leaves. The host draws the pile in its bottom band
// under the transcript (#EXP-1782: the band's measured height is where the
// transcript ends, clipped there, no fade or gradient; it lifts the jump
// button). A tap on a card opens its sheet ([DockSheet]: a pinned header,
// ONE scrolling body ([DockSheetBody]), a pinned footer ([DockSheetFooter]),
// at most `sheet.maxHeightFraction` of the screen). N-6: the sheet is a
// SHEET host (GlassSheet provides PickerPresentation.Inline): every picker or
// menu opened in it discloses inline ([GlassHostMenu]), never a second surface.

/** The tint of a card's glyph and label ×4 (web `TINT_CLASS`). */
@Composable
internal fun dockTint(tint: Dock.Tint): Color = when (tint) {
    Dock.Tint.Plan -> MaterialTheme.colorScheme.primary
    Dock.Tint.Question -> DesignTokens.Semantic.Yellow
    Dock.Tint.Muted -> MaterialTheme.colorScheme.onSurfaceVariant
    Dock.Tint.Warning -> DesignTokens.Semantic.Yellow
}

/** A card's concept icon (dock.json `icons` + the hosts' banner concepts). */
internal fun dockIcon(concept: String): ImageVector = when (concept) {
    Dock.Icons.PLAN -> ExpIcons.codingPlan
    Dock.Icons.QUESTION -> ExpIcons.uiHelp
    Dock.Icons.TASKS -> ExpIcons.traceTodo
    Dock.Icons.QUEUED -> ExpIcons.uiQueued
    Dock.Icons.SUGGESTIONS -> ExpIcons.uiChecklist
    "ui-usage" -> ExpIcons.uiUsage
    "coding-compact" -> ExpIcons.codingCompact
    "ui-device-offline" -> ExpIcons.uiDeviceOffline
    "ui-refresh" -> ExpIcons.uiRefresh
    "ui-loading" -> ExpIcons.uiLoading
    // EXP-1374: the session's own state cards (session-card.json `icons`).
    "run-pause" -> ExpIcons.runPause
    "trace-background" -> ExpIcons.traceBackground
    // #EXP-1405: a queued session waiting for its device.
    "ui-clock" -> ExpIcons.uiClock
    // #FEED-354: a watchdog flag (unclaimed, stuck, start_failed).
    "ui-warning" -> ExpIcons.uiWarning
    else -> ExpIcons.uiInfo
}

private val Muted: Color
    @Composable get() = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary)

/**
 * The cards of THE Dock: the pile (or the single card) and, while [openId]
 * names an expandable card, its sheet. [sheet] draws an open card's content
 * (a [DockSheetBody] then an optional [DockSheetFooter]); [action] a banner's
 * button. Draws nothing without rows.
 */
@Composable
fun DockCards(
    rows: List<Dock.Row>,
    openId: String?,
    onOpenChange: (String?) -> Unit,
    modifier: Modifier = Modifier,
    action: (@Composable (Dock.Row) -> Unit)? = null,
    initialExpanded: Boolean = false,
    /** A whole-card press the host takes itself (true = taken): the front card. */
    onPress: ((Dock.Row) -> Boolean)? = null,
    sheet: @Composable ColumnScope.(row: Dock.Row, scope: DockSheetScope, close: () -> Unit) -> Unit,
) {
    var expanded by remember { mutableStateOf(initialExpanded) }
    val view = Dock.dock(rows, expanded, openId)
    // #EXP-1538: open → first card, for :macrobenchmark (`Dock.openToVisible`).
    val traceCookie = remember { DOCK_TRACE_COOKIES++.also { perfTraceBegin(DOCK_OPEN_TRACE, it) } }
    val traced = remember { booleanArrayOf(false) }
    if (!traced[0] && rows.isNotEmpty()) {
        traced[0] = true
        perfTraceEnd(DOCK_OPEN_TRACE, traceCookie)
    }
    // A Dock that never held a card closes its section when it goes.
    DisposableEffect(traceCookie) {
        onDispose {
            if (!traced[0]) {
                traced[0] = true
                perfTraceEnd(DOCK_OPEN_TRACE, traceCookie)
            }
        }
    }
    // Release train 2026-10-23 (N-12 F2): the open card vanished (the run
    // ended, the ask was answered): forget its id, or a later row with the
    // same fixed id (`tasks`, `queued`, `banner:*`) reopens the sheet unasked.
    LaunchedEffect(openId, view.openId) {
        if (openId != null && view.openId == null) onOpenChange(null)
    }
    if (view.mode != Dock.Mode.None) {
        DockPile(
            rows = view.rows,
            expanded = view.mode == Dock.Mode.Fanned,
            single = view.mode == Dock.Mode.Single,
            onExpandedChange = { expanded = it },
            onOpen = { row ->
                if (row.expandable) {
                    expanded = false
                    onOpenChange(row.id)
                }
            },
            action = action,
            onPress = onPress,
            modifier = modifier,
        )
    }
    val open = view.openId?.let { id -> rows.firstOrNull { it.id == id } }
    if (open != null) {
        val close = { onOpenChange(null) }
        DockSheet(row = open, onDismiss = close) { scope -> sheet(open, scope, close) }
    }
}

private const val DOCK_OPEN_TRACE = "Dock.openToVisible"
private var DOCK_TRACE_COOKIES = 0

/**
 * The pile: every card placed by [ToastStack.stackLayout] (measured heights),
 * the front one last; collapsed = the older cards peek out above it, their
 * words hidden; a tap on it fans it (the next tap on a card opens the card).
 * Motion `pile` (slow, standard easing); reduce motion = no movement.
 */
@Composable
fun DockPile(
    rows: List<Dock.Row>,
    expanded: Boolean,
    onExpandedChange: (Boolean) -> Unit,
    onOpen: (Dock.Row) -> Unit,
    modifier: Modifier = Modifier,
    single: Boolean = false,
    action: (@Composable (Dock.Row) -> Unit)? = null,
    onPress: ((Dock.Row) -> Boolean)? = null,
) {
    val density = LocalDensity.current
    val reduce = LocalReduceMotion.current
    val heights = remember { mutableStateMapOf<String, Int>() }
    val fanned = expanded || single
    val layout = ToastStack.stackLayout(
        rows.map { row -> with(density) { (heights[row.id] ?: 0).toDp().value.toDouble() } },
        expanded = fanned,
        anchoredBottom = true,
        constants = Dock.STACK,
    )
    val spec = Motion.slow<Dp>(reduce)
    val boxHeight by animateDpAsState(layout.height.dp, spec, label = "dock-pile-height")
    val frontId = rows.lastOrNull()?.id
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(boxHeight)
            .testTag(Dock.TestIds.PILE),
    ) {
        rows.forEachIndexed { index, row -> key(row.id) {
            val item = layout.items[index]
            val front = row.id == frontId
            val offset by animateDpAsState(item.offset.dp, spec, label = "dock-card-offset")
            val floatSpec = Motion.slow<Float>(reduce)
            val scale by animateFloatAsState(item.scale.toFloat(), floatSpec, label = "dock-card-scale")
            val alpha by animateFloatAsState(if (item.visible) 1f else 0f, floatSpec, label = "dock-card-alpha")
            // #EXP-1538 (dock.json `motion.enter`): every card, the ones there
            // when the view opens included, fades in rising `stack.gap` into
            // its place, decelerating; reduce motion = the fade only.
            val enter = remember { Animatable(0f) }
            LaunchedEffect(Unit) {
                enter.animateTo(1f, Motion.standard(reduceMotion = false, easing = DesignTokens.Motion.Ease.Decelerate))
            }
            val rise = with(density) { Dock.STACK.gap.dp.toPx() }
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    // #EXP-1585: a card takes its own height, never the
                    // pile's animated one. The pile starts at 0 (no height
                    // measured yet), so a card measured inside it read 0,
                    // the pile stayed 0 and a LONE card never showed (two
                    // or more grew out of it through the peek offsets).
                    .wrapContentHeight(align = Alignment.Top, unbounded = true)
                    .offset(y = offset)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        this.alpha = alpha * enter.value
                        if (!reduce) translationY = (1f - enter.value) * rise.toFloat()
                        transformOrigin = TransformOrigin(0.5f, 0f)
                    }
                    .onSizeChanged { size -> if (heights[row.id] != size.height) heights[row.id] = size.height },
            ) {
                DockCard(
                    row = row,
                    hidden = !fanned && !front,
                    action = action?.let { draw -> { draw(row) } },
                    // Release train 2026-10-23 (N-12 F5, iOS `allowsHitTesting`):
                    // a card beyond `stack.visible` takes no tap.
                    onOpen = if (!item.visible) {
                        null
                    } else {
                        {
                            // A touch fans the pile first; the next touch opens.
                            if (!(front && onPress?.invoke(row) == true)) {
                                if (!fanned) onExpandedChange(true) else onOpen(row)
                            }
                        }
                    },
                )
            }
        } }
    }
}

/**
 * A DockCard collapsed: the AskCard chrome (the kind glyph, the tinted label,
 * the muted caption, the trailing meta) over the ONE title line and the open
 * chevron (an expandable card) or the banner's [action]. [hidden] = a card
 * behind the front one while piled (its chrome peeks, its words do not).
 */
@Composable
fun DockCard(
    row: Dock.Row,
    modifier: Modifier = Modifier,
    onOpen: (() -> Unit)? = null,
    action: (@Composable () -> Unit)? = null,
    hidden: Boolean = false,
) {
    val tint = dockTint(row.tint)
    val shape = RoundedCornerShape(GlassTokens.CardRadius)
    // A piled card behind the front one still takes the tap that fans.
    val pressable = onOpen != null && (row.expandable || hidden)
    // Release train 2026-10-23 (N-12 F5, iOS `onTapGesture`): a front banner
    // still takes the tap that fans or re-piles, without a button's role.
    val tappable = onOpen != null && !pressable
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            // ONE gray ×4: the card composite under the card hairline.
            .background(GlassTokens.OpaqueCardFill, shape)
            .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
            .then(
                when {
                    pressable -> Modifier.clickable(role = Role.Button) { onOpen?.invoke() }
                    tappable -> Modifier.clickable(interactionSource = null, indication = null) { onOpen?.invoke() }
                    else -> Modifier
                },
            )
            .then(
                if (hidden) {
                    Modifier.clearAndSetSemantics {}
                } else if (pressable) {
                    Modifier.semantics(mergeDescendants = true) { contentDescription = "${row.label}: ${row.title}" }
                } else {
                    Modifier
                },
            )
            .padding(12.dp)
            .testTag(Dock.TestIds.CARD),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val words = if (hidden) Modifier.alpha(0f) else Modifier
        Icon(
            dockIcon(row.icon),
            contentDescription = null,
            modifier = words.padding(top = 2.dp).size(14.dp),
            tint = tint,
        )
        Column(modifier = words.weight(1f)) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                // #EXP-2293 (decision-card.json FOLD): a folded ask = the
                // status dot + the muted `Needs you · Plan`, no tinted label.
                if (row.kind.isAsk) DecisionStatusDot()
                Text(
                    row.label,
                    style = MaterialTheme.typography.labelSmall.copy(
                        fontSize = 12.sp,
                        fontWeight = if (row.kind.isAsk) FontWeight.Normal else FontWeight.Medium,
                    ),
                    color = if (row.kind.isAsk) Muted else tint,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                row.caption?.let {
                    Text(
                        it,
                        modifier = Modifier.weight(1f, fill = false),
                        style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                        color = Muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (row.meta != null) {
                    Spacer(Modifier.weight(1f))
                    Text(
                        row.meta,
                        style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                        color = Muted,
                        maxLines = 1,
                    )
                }
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    row.title,
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyMedium.copy(fontSize = 14.sp),
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = 0.9f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (row.expandable) {
                    Icon(ExpIcons.uiChevronRight, contentDescription = null, modifier = Modifier.size(14.dp), tint = Muted)
                } else if (action != null) {
                    action()
                }
            }
        }
    }
}

/** What an open sheet's content may set: the header's trailing meta (the
 *  plan's "Question 2 of 3"). */
@Stable
class DockSheetScope {
    var meta: String? by mutableStateOf(null)

    /** Closes the sheet; null = not in a sheet. */
    var close: (() -> Unit)? = null
}

/**
 * THE sheet a DockCard opens into: THE [GlassSheet] (fitted, at most
 * `sheet.maxHeightFraction` of the screen, the grabber, drag to dismiss)
 * wearing the Dock's chrome ([DockSheetChrome]).
 */
@Composable
fun DockSheet(
    row: Dock.Row,
    onDismiss: () -> Unit,
    /** #EXP-1493: a plan sheet's header glyph opening THE plan page. */
    onOpenFull: (() -> Unit)? = null,
    content: @Composable ColumnScope.(DockSheetScope) -> Unit,
) {
    // ONE gray ×4: the sheet wears the card's fill, not the sheet's darker ground.
    GlassSheet(
        title = null,
        onDismiss = onDismiss,
        modifier = Modifier.testTag(Dock.TestIds.SHEET),
        containerColor = GlassTokens.OpaqueCardFill,
    ) {
        DockSheetChrome(row = row, onClose = onDismiss, onOpenFull = onOpenFull, content = content)
    }
}

/** The sheet's face: the pinned header (the card's glyph, label, caption, the
 *  content's meta, the close glyph) over the content. The live sheet and the
 *  styleguide's static frame share it. */
@Composable
fun ColumnScope.DockSheetChrome(
    row: Dock.Row,
    onClose: (() -> Unit)?,
    scope: DockSheetScope = remember(row.id) { DockSheetScope() },
    /** #EXP-1493: the `ui-fullscreen` glyph opening THE plan page; null = none. */
    onOpenFull: (() -> Unit)? = null,
    content: @Composable ColumnScope.(DockSheetScope) -> Unit,
) {
    scope.close = onClose
    val tint = dockTint(row.tint)
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, top = 4.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(dockIcon(row.icon), contentDescription = null, modifier = Modifier.size(14.dp), tint = tint)
        Text(
            row.label,
            style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Medium),
            color = tint,
            maxLines = 1,
        )
        row.caption?.let {
            Text(
                it,
                modifier = Modifier.weight(1f, fill = false),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                color = Muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Spacer(Modifier.weight(1f))
        scope.meta?.let {
            Text(
                it,
                modifier = Modifier.testTag("plan-card-step"),
                style = MaterialTheme.typography.labelSmall.copy(fontSize = 12.sp, fontWeight = FontWeight.Normal),
                color = Muted,
                maxLines = 1,
            )
        }
        if (onOpenFull != null) {
            Box(
                modifier = Modifier
                    .size(24.dp)
                    .clip(CircleShape)
                    .clickable(role = Role.Button, onClick = onOpenFull)
                    .semantics { contentDescription = PlanPage.Copy.OPEN_FULL }
                    .testTag(PlanPage.TestIds.OPEN_PLAN),
                contentAlignment = Alignment.Center,
            ) {
                Icon(ExpIcons.uiFullscreen, contentDescription = null, modifier = Modifier.size(14.dp), tint = Muted)
            }
        }
        // The ghost icon-xs close (24dp).
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(CircleShape)
                .then(if (onClose != null) Modifier.clickable(role = Role.Button, onClick = onClose) else Modifier)
                .semantics { contentDescription = Dock.Copy.CLOSE }
                .testTag(Dock.TestIds.CLOSE),
            contentAlignment = Alignment.Center,
        ) {
            Icon(ExpIcons.uiClose, contentDescription = null, modifier = Modifier.size(14.dp), tint = Muted)
        }
    }
    content(scope)
}

/** The sheet's ONE scrolling region. */
@Composable
fun ColumnScope.DockSheetBody(content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .weight(1f, fill = false)
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(start = 16.dp, end = 16.dp, bottom = 12.dp)
            .testTag(Dock.TestIds.SHEET_BODY),
        content = content,
    )
}

/** The sheet's pinned footer: the primary actions, a hairline above it.
 *  N-6 + N-14: a ROW host: a menu opened in it (the plan's Yes split with
 *  "Yes, and start with a fresh context") discloses its rows under the
 *  footer's row, as wide as it, never as a popup over the sheet. */
@Composable
fun DockSheetFooter(content: @Composable ColumnScope.() -> Unit) {
    val slot = remember { InlinePickerSlot() }
    Column(Modifier.fillMaxWidth().testTag(Dock.TestIds.SHEET_FOOTER)) {
        HorizontalDivider(thickness = GlassTokens.Hairline, color = GlassTokens.StrokeCard)
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CompositionLocalProvider(
                LocalPickerPresentation provides PickerPresentation.Inline,
                LocalInlinePickerSlot provides slot,
            ) {
                content()
            }
            InlinePickerSlotRows(slot)
        }
    }
}

/** The styleguide's sheet at rest (no window): the same chrome in a box
 *  wearing the sheet's face, [height] tall. */
@Composable
fun DockSheetSpecimenFrame(
    row: Dock.Row,
    modifier: Modifier = Modifier,
    height: Dp = 360.dp,
    /** A plan sheet's `ui-fullscreen` glyph (plan-page.json `copy.openFull`). */
    onOpenFull: (() -> Unit)? = null,
    content: @Composable ColumnScope.(DockSheetScope) -> Unit,
) {
    val shape = RoundedCornerShape(topStart = Dock.SHEET_RADIUS.dp, topEnd = Dock.SHEET_RADIUS.dp)
    Column(
        modifier = modifier
            .fillMaxWidth()
            .height(height)
            .clip(shape)
            .background(GlassTokens.OpaqueCardFill, shape)
            .border(GlassTokens.Hairline, GlassTokens.StrokeCard, shape)
            .padding(top = 12.dp),
    ) {
        // The live sheet's host rule (GlassSheet): pickers inside open inline.
        CompositionLocalProvider(LocalPickerPresentation provides PickerPresentation.Inline) {
            DockSheetChrome(row = row, onClose = null, onOpenFull = onOpenFull, content = content)
        }
    }
}

/**
 * AUTO-OPEN (dock.json): the plan or question that just arrived opens its
 * sheet while the view is in front ([enabled] and the screen resumed). Until
 * the host's data has loaded ([ready]: the relay live, the chat's rows in)
 * and for `autoOpenGraceMs` after that, every card shown only seeds the
 * memory, so what already waited never opens itself; every id seen is
 * remembered so a card never re-opens.
 */
@Composable
fun DockAutoOpen(rows: List<Dock.Row>, enabled: Boolean, ready: Boolean = true, onOpen: (String) -> Unit) {
    val seen = remember { mutableSetOf<String>() }
    var readyAt by remember { mutableStateOf<Long?>(null) }
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    val open by rememberUpdatedState(onOpen)
    val key = rows.map { it.id to it.kind }
    LaunchedEffect(key, ready) {
        val ids = key.map { it.first }
        if (!ready) {
            readyAt = null
            seen += ids
            return@LaunchedEffect
        }
        val now = System.currentTimeMillis()
        val since = readyAt ?: now.also { readyAt = it }
        if (now - since < Dock.AUTO_OPEN_GRACE_MS) {
            seen += ids
            return@LaunchedEffect
        }
        val next = Dock.dockAutoOpen(seen, key)
        seen += ids
        if (next != null && enabled && lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) open(next)
    }
}

