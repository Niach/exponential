package com.exponential.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.Chats
import com.exponential.app.domain.NavBadges
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

// #EXP-2109 (chats.json `shell.dock`): THE phone's bottom bar. DOCKED, the full
// width, an opaque `popover` fill over the safe area with one hairline on top;
// `shell.tabs` in five equal cells, an icon over its label, muted, the
// selected one in the foreground colour. The Assistant's cell has no label: the
// Exponential mark on a round card-fill disc raised over the bar's top edge,
// in a ring of the page's background; selected = a soft foreground glow.

/** How far the disc stands over the bar's top edge, its ring included. */
private val DiscTop: Dp = (Chats.Shell.Dock.RAISE + Chats.Shell.Dock.RING).dp

/** The bar's height over the system nav inset, the raised disc included. */
val PhoneDockHeight: Dp = Chats.Shell.Dock.HEIGHT.dp + DiscTop

/** The `shell.tabs` glyph of a tab (`tabIcons`), by concept. */
private fun tabIcon(tab: String): ImageVector =
    Chats.Shell.TAB_ICONS[tab]?.let { ExpIcons.byConcept(it) } ?: ExpIcons.navChats

private fun tabTestTag(tab: String): String = when (tab) {
    "chats" -> Chats.TestIds.TAB_CHATS
    "teams" -> Chats.TestIds.TAB_TEAMS
    "assistant" -> Chats.TestIds.TAB_ASSISTANT
    "new" -> Chats.TestIds.TAB_NEW
    else -> Chats.TestIds.TAB_MORE
}

/** A tab's name to assistive tech, its count included. */
private fun dockLabel(tab: String, badge: NavBadges.Badge): String {
    val count = NavBadges.countBadgeLabel(badge.count)
    val label = Chats.Copy.TABS.getValue(tab)
    return if (count.isEmpty()) label else "$label, $count"
}

/** How far the disc's badge hangs past the disc's own box. */
private val BADGE_HANG: Dp = 2.dp

@Composable
fun PhoneDock(
    /** The lit tab (`shell.pages`), null while none is; while New is open only New lights. */
    selected: String?,
    /** The New popup is up: its cell lights and wears `openIcon`. */
    newOpen: Boolean,
    /** #EXP-2171: the More menu is up: its cell lights. */
    moreOpen: Boolean = false,
    /** #EXP-2696: the New composer keeps a draft: New wears its dot. */
    newDraft: Boolean = false,
    /** THE count badges (nav-badges.json), by tab: Chats, Teams, the Assistant's disc. */
    badges: Map<String, NavBadges.Badge>,
    onSelect: (tab: String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val dock = Chats.Shell.Dock
    Box(modifier = modifier.fillMaxWidth()) {
        Box(
            modifier = Modifier
                .matchParentSize()
                .padding(top = DiscTop)
                .background(DesignTokens.Palette.Popover)
                .drawBehind {
                    drawLine(GlassTokens.StrokeCard, Offset.Zero, Offset(size.width, 0f), GlassTokens.Hairline.toPx().coerceAtLeast(1f))
                }
                // One surface: a press between the cells never reaches the page.
                .pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false) } },
        )
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(top = DiscTop, start = 6.dp, end = 6.dp)
                .height(dock.HEIGHT.dp),
        ) {
            Chats.Shell.TABS.forEach { tab ->
                if (tab == "assistant") {
                    Spacer(Modifier.weight(1f))
                } else {
                    DockCell(
                        tab = tab,
                        icon = if (tab == "new" && newOpen) ExpIcons.byConcept(Chats.Shell.NewMenu.OPEN_ICON) ?: ExpIcons.uiClose else tabIcon(tab),
                        selected = when (tab) {
                            "new" -> newOpen
                            "more" -> moreOpen || (!newOpen && selected == tab)
                            else -> !newOpen && !moreOpen && selected == tab
                        },
                        badge = badges[tab] ?: NavBadges.NONE,
                        onClick = { onSelect(tab) },
                        dot = tab == "new" && newDraft && !newOpen,
                    )
                }
            }
        }
        AssistantDisc(
            selected = !newOpen && !moreOpen && selected == "assistant",
            badge = badges["assistant"] ?: NavBadges.NONE,
            onClick = { onSelect("assistant") },
            modifier = Modifier.align(Alignment.TopCenter),
        )
    }
}

@Composable
private fun RowScope.DockCell(
    tab: String,
    icon: ImageVector,
    selected: Boolean,
    badge: NavBadges.Badge,
    onClick: () -> Unit,
    /** #EXP-2696: the New composer's draft dot. */
    dot: Boolean = false,
) {
    val dock = Chats.Shell.Dock
    val label = Chats.Copy.TABS.getValue(tab)
    val tint = if (selected) MaterialTheme.colorScheme.onSurface else DesignTokens.Palette.MutedForeground
    Column(
        modifier = Modifier
            .weight(1f)
            .fillMaxHeight()
            .testTag(tabTestTag(tab))
            .semantics(mergeDescendants = true) {
                this.selected = selected
                contentDescription = dockLabel(tab, badge)
            }
            .clickable(role = Role.Tab, interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Box {
            Icon(icon, contentDescription = null, modifier = Modifier.size(dock.ICON.dp), tint = tint)
            CountBadge(
                badge,
                modifier = Modifier.align(Alignment.TopStart).offset(x = (dock.ICON / 2 + 4).dp, y = (-6).dp),
                testTag = "${tabTestTag(tab)}-badge",
            )
            if (dot) {
                Box(
                    Modifier
                        .align(Alignment.TopEnd)
                        .offset(x = 3.dp, y = (-2).dp)
                        .size(7.dp)
                        .background(DesignTokens.Palette.Primary, androidx.compose.foundation.shape.CircleShape)
                        .testTag(com.exponential.app.domain.NewComposer.TestIds.DOT),
                )
            }
        }
        Spacer(Modifier.height(dock.GAP.dp))
        Text(
            label,
            style = MaterialTheme.typography.labelSmall.copy(
                fontSize = dock.LABEL.sp,
                lineHeight = (dock.LABEL + 3).sp,
                letterSpacing = 0.sp,
                fontWeight = FontWeight.Medium,
            ),
            color = tint,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun AssistantDisc(selected: Boolean, badge: NavBadges.Badge, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val dock = Chats.Shell.Dock
    val outer = (dock.DISC + dock.RING * 2).dp
    val ground = DesignTokens.Palette.Background
    val foreground = MaterialTheme.colorScheme.onSurface
    // Over the disc, never clipped by it: its corner, as on the FAB.
    Box(modifier) {
        Box(
            modifier = Modifier
                .size(outer)
                .drawBehind {
                    if (selected) {
                        val ring = size.width / 2f
                        val glow = ring + dock.GLOW.dp.toPx()
                        drawCircle(
                            Brush.radialGradient(
                                0f to foreground.copy(alpha = 0.12f),
                                ring / glow to foreground.copy(alpha = 0.12f),
                                1f to Color.Transparent,
                                center = center,
                                radius = glow,
                            ),
                            radius = glow,
                        )
                    }
                    drawCircle(ground)
                }
                .padding(dock.RING.dp)
                .clip(CircleShape)
                .background(DesignTokens.Palette.Card)
                .border(GlassTokens.Hairline, GlassTokens.StrokeCard, CircleShape)
                .testTag(Chats.TestIds.TAB_ASSISTANT)
                .semantics {
                    this.selected = selected
                    contentDescription = dockLabel("assistant", badge)
                }
                .clickable(role = Role.Tab, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) {
            ExponentialMark(size = dock.MARK.dp, tint = foreground)
        }
        CountBadge(
            badge,
            modifier = Modifier
                .align(Alignment.TopEnd)
                .offset(x = BADGE_HANG - dock.RING.dp, y = dock.RING.dp - BADGE_HANG)
                .clearAndSetSemantics { testTag = "${Chats.TestIds.TAB_ASSISTANT}-badge" },
        )
    }
}

/**
 * The New popup (`shell.newMenu`): the glass menu over the New cell, `gap` above
 * the bar, its items in order. [insetBottom] = what stands under the bar (the
 * system nav inset; null = read it).
 */
@Composable
fun PhoneNewMenu(
    /** False while the viewer has no board: Issue is dimmed and inert. */
    issueEnabled: Boolean,
    onPick: (item: String) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    insetBottom: Dp? = null,
) {
    val menu = Chats.Shell.NewMenu
    PhoneDockMenu(
        tab = "new",
        items = menu.ITEMS.map { item ->
            PhoneDockMenuItem(item, Chats.Copy.NEW_MENU.getValue(item), menu.ICONS.getValue(item), enabled = item != "issue" || issueEnabled)
        },
        testTag = Chats.TestIds.NEW_MENU,
        rowTestTag = Chats.TestIds.NEW_MENU_ROW,
        onPick = onPick,
        onDismiss = onDismiss,
        modifier = modifier,
        insetBottom = insetBottom,
    )
}

/**
 * #EXP-2171 (chats.json `shell.moreMenu`): the More tab's menu, opened UPWARDS
 * over its cell like New's: [Chats.Shell.MoreMenu.ITEMS] in order, each its
 * glyph and label and its destination's count badge ([badges], by item).
 */
@Composable
fun PhoneMoreMenu(
    onPick: (item: String) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    badges: Map<String, NavBadges.Badge> = emptyMap(),
    insetBottom: Dp? = null,
) {
    val menu = Chats.Shell.MoreMenu
    PhoneDockMenu(
        tab = "more",
        items = menu.ITEMS.map { item ->
            PhoneDockMenuItem(item, menu.COPY.getValue(item), menu.ICONS.getValue(item), badge = badges[item] ?: NavBadges.NONE)
        },
        testTag = Chats.TestIds.MORE_MENU,
        rowTestTag = Chats.TestIds.MORE_MENU_ROW,
        onPick = onPick,
        onDismiss = onDismiss,
        modifier = modifier,
        insetBottom = insetBottom,
    )
}

/** One row of a dock menu: [icon] = a concept name. */
data class PhoneDockMenuItem(
    val id: String,
    val label: String,
    val icon: String,
    val enabled: Boolean = true,
    val badge: NavBadges.Badge = NavBadges.NONE,
)

/** A dock cell's glass menu, `newMenu`'s geometry, centred over [tab]'s cell. */
@Composable
private fun PhoneDockMenu(
    tab: String,
    items: List<PhoneDockMenuItem>,
    testTag: String,
    rowTestTag: String,
    onPick: (item: String) -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    insetBottom: Dp? = null,
) {
    val menu = Chats.Shell.NewMenu
    BoxWithConstraints(
        modifier = modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.6f))
            .pointerInput(Unit) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).consume()
                    onDismiss()
                }
            },
    ) {
        val cell = maxWidth / Chats.Shell.TABS.size
        val centre = cell * Chats.Shell.TABS.indexOf(tab) + cell / 2
        val left = (centre - menu.WIDTH.dp / 2).coerceIn(8.dp, (maxWidth - menu.WIDTH.dp - 8.dp).coerceAtLeast(8.dp))
        val shape = RoundedCornerShape(menu.RADIUS.dp)
        Column(
            modifier = Modifier
                .align(Alignment.BottomStart)
                .then(if (insetBottom == null) Modifier.navigationBarsPadding() else Modifier.padding(bottom = insetBottom))
                .padding(bottom = (Chats.Shell.Dock.HEIGHT + menu.GAP).dp)
                .offset(x = left)
                .width(menu.WIDTH.dp)
                .clip(shape)
                .background(GlassMenuDefaults.ContainerColor)
                .border(GlassTokens.Hairline, GlassTokens.StrokeStrong, shape)
                .padding(6.dp)
                .testTag(testTag),
        ) {
            items.forEach { item ->
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(menu.ROW_HEIGHT.dp)
                        .alpha(if (item.enabled) 1f else TextEmphasis.Tertiary)
                        .testTag("$rowTestTag-${item.id}")
                        .clickable(enabled = item.enabled) { onPick(item.id) }
                        .padding(horizontal = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Icon(
                        ExpIcons.byConcept(item.icon) ?: ExpIcons.uiAdd,
                        contentDescription = null,
                        modifier = Modifier.size(20.dp),
                        tint = GlassMenuDefaults.TextColor,
                    )
                    Text(
                        item.label,
                        style = MaterialTheme.typography.bodyLarge.copy(fontSize = 15.sp, letterSpacing = 0.sp),
                        color = GlassMenuDefaults.TextColor,
                        modifier = Modifier.weight(1f),
                    )
                    CountBadge(item.badge)
                }
            }
        }
    }
}

/**
 * chats.json `shell.dock`: what a page under the docked bar reserves above
 * the nav-bar inset, the bar and the part of the Assistant disc's ring that
 * rises above it (iOS `PhoneDockMetrics.clearance`, web `PAGE_END_CLEARANCE`).
 */
val DockClearance: Dp = (Chats.Shell.Dock.HEIGHT + Chats.Shell.Dock.RAISE + Chats.Shell.Dock.RING).dp

/**
 * #EXP-2217: the clearance of the page on screen: [DockClearance] on a page
 * the bar stands on (the shell's `Docked` provides it), 0 elsewhere and while
 * the keyboard hides the bar. Spent INSIDE the page's scroll ([pageEnd]), so
 * the last row scrolls clear of the raised disc while the page still runs
 * under the glass, as on iOS (`phoneDockInset`) and the web.
 */
val LocalDockClearance = compositionLocalOf { 0.dp }

/**
 * The end of a scrolling page's content: chain it INSIDE the scroll, after
 * the page's own padding (`.verticalScroll(…).padding(16.dp).pageEnd()`).
 * A no-op off the dock.
 */
fun Modifier.pageEnd(): Modifier = composed { padding(bottom = LocalDockClearance.current) }

/** [pageEnd] for a lazy list: its contentPadding with the dock clearance
 *  added to the bottom. */
@Composable
fun PaddingValues.pageEnd(): PaddingValues {
    val clearance = LocalDockClearance.current
    if (clearance == 0.dp) return this
    val direction = LocalLayoutDirection.current
    return PaddingValues(
        start = calculateStartPadding(direction),
        top = calculateTopPadding(),
        end = calculateEndPadding(direction),
        bottom = calculateBottomPadding() + clearance,
    )
}

/**
 * A page whose content must stay WHOLLY above the bar (the Assistant tab's
 * pinned composer) ends [DockClearance] above the screen's own nav-bar inset,
 * and lower by the keyboard while it is up (the bar hides).
 */
fun Modifier.aboveDock(): Modifier = composed {
    val ime = WindowInsets.ime
    val nav = WindowInsets.navigationBars
    layout { measurable, constraints ->
        val keyboard = (ime.getBottom(this) - nav.getBottom(this)).coerceAtLeast(0)
        val inset = (DockClearance.roundToPx() - keyboard).coerceAtLeast(0)
        val height = (constraints.maxHeight - inset).coerceAtLeast(0)
        val placeable = measurable.measure(constraints.copy(minHeight = minOf(constraints.minHeight, height), maxHeight = height))
        layout(placeable.width, placeable.height + inset) { placeable.place(0, 0) }
    }
}
