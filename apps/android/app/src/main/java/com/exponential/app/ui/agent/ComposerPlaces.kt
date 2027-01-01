package com.exponential.app.ui.agent

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.exponential.app.domain.NewComposer
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.GenUiTab
import com.exponential.app.ui.components.GenUiTabsBar
import com.exponential.app.ui.components.tabDensity
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.inkColor
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.Ink
import kotlin.math.abs

// #EXP-2974 (new-composer.json): WHERE A NEW MESSAGE GOES STAYS IN SIGHT. The
// top row = one genUI tab per target while they are few and all fit, else
// three fixed places: Issue · the agent picker · the device picker. A picker
// only opens its menu (THE genUI Select's sheet); a pick there, never the
// press, changes the recipient.

/** The row's room besides its tabs (dp): between two neighbours, and between
 *  two with the devices' divider between them (theme recipe `Tabs`, `quiet`). */
internal data class TabsMetrics(val gap: Float = 2f, val divider: Float = 13f)

/** A quiet tab around its label (dp): the padding, the glyph and its gap. */
private const val TAB_CHROME = 40f

/** `fits`: every tab at its natural width within [room] (dp). Unmeasured = it fits. */
internal fun tabsFit(tabs: List<NewComposer.Tab>, room: Float?, metrics: TabsMetrics = TabsMetrics(), widthOf: (NewComposer.Tab) -> Float): Boolean {
    if (room == null || room <= 0f) return true
    var used = 0f
    tabs.forEachIndexed { index, tab ->
        used += widthOf(tab) + if (index == 0) 0f else if (tab.separatorBefore) metrics.divider else metrics.gap
    }
    return used <= room + 0.5f
}

/** The pickers' widths in [room]: each up to half, one that needs less
 *  giving the rest to the other. */
internal fun pickerWidths(natural: List<Int>, room: Int): List<Int> {
    val space = room.coerceAtLeast(0)
    if (natural.sum() <= space) return natural
    if (natural.size != 2) return natural.map { minOf(it, space / natural.size) }
    val (first, second) = natural
    val half = space / 2
    return when {
        first <= half -> listOf(first, space - first)
        second <= half -> listOf(space - second, second)
        else -> listOf(half, space - half)
    }
}

/** What a picker is called: its title, then the target it shows. */
internal fun placeDescription(place: NewComposer.Place): String {
    val title = placeTitle(place.kind)
    return if (place.label == title) title else "$title: ${place.label}"
}

private fun placeTitle(kind: NewComposer.TabKind): String =
    if (kind == NewComposer.TabKind.Agent) NewComposer.Copy.AGENT else NewComposer.Copy.DEVICE

/** The top row over [tabs]: [icons] = each target's glyph, [iconColors] = an
 *  agent's colour on it; [openMenu] = the styleguide's open picker. */
@Composable
internal fun NewComposerTargetsRow(
    tabs: NewComposer.Tabs,
    icons: Map<String, String>,
    iconColors: Map<String, String>,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
    openMenu: NewComposer.TabKind? = null,
) {
    val density = tabDensity()
    val measurer = rememberTextMeasurer()
    // The painted tabs' own widths, kept for when the row is grouped; a tab
    // never painted yet is measured from its label.
    val painted = remember(density.density, density.fontScale) { mutableStateMapOf<String, Float>() }
    var metrics by remember(density.density, density.fontScale) { mutableStateOf(TabsMetrics()) }
    val textStyle = MaterialTheme.typography.bodyMedium.merge(PLACE_TEXT)
    BoxWithConstraints(modifier) {
        val room = maxWidth.value
        val natural = remember(tabs.tabs, density.density, density.fontScale, textStyle) {
            tabs.tabs.associate { tab ->
                tab.value to TAB_CHROME + with(density) { measurer.measure(tab.label, textStyle, maxLines = 1, density = density).size.width.toDp().value }
            }
        }
        val fits = tabsFit(tabs.tabs, room, metrics) { tab -> painted[tab.label] ?: natural.getValue(tab.value) }
        val row = NewComposer.row(tabs.tabs, tabs.selected, tabs.state, NewComposer.FormFactor.Phone, fits)
        if (row.grouped) {
            ComposerPlacesRow(row.places, tabs.tabs, icons, iconColors, onPick, textStyle, openMenu)
        } else {
            GenUiTabsBar(
                tabs = tabs.tabs.map { tab ->
                    GenUiTab(
                        value = tab.value,
                        label = tab.label,
                        icon = icons[tab.value],
                        iconColor = iconColors[tab.value],
                        separatorBefore = tab.separatorBefore,
                    )
                },
                selected = tabs.selected,
                onSelect = onPick,
                modifier = Modifier.fillMaxWidth().testTag(NewComposer.TestIds.TABS),
                variant = NEW_COMPOSER_TABS_VARIANT,
                surfaceId = "new-composer-tabs",
                onPainted = { frames ->
                    for ((label, frame) in frames) {
                        if (abs((painted[label] ?: 0f) - frame.width) >= 0.5f) painted[label] = frame.width
                    }
                    measuredMetrics(frames.map { it.second }, tabs.tabs, metrics)?.let { metrics = it }
                },
            )
        }
    }
}

/** The painted row's own spacing; null = nothing new (or another tab list's frames). */
private fun measuredMetrics(frames: List<Rect>, tabs: List<NewComposer.Tab>, before: TabsMetrics): TabsMetrics? {
    if (frames.size != tabs.size) return null
    var next = before
    for (index in 1 until frames.size) {
        val space = (frames[index].left - frames[index - 1].right).coerceAtLeast(0f)
        next = if (tabs[index].separatorBefore) next.copy(divider = space) else next.copy(gap = space)
    }
    return next.takeIf { abs(it.gap - before.gap) >= 0.5f || abs(it.divider - before.divider) >= 0.5f }
}

/** The GROUPED row: Issue keeps its width, the pickers share the rest. */
@Composable
private fun ComposerPlacesRow(
    places: List<NewComposer.Place>,
    tabs: List<NewComposer.Tab>,
    icons: Map<String, String>,
    iconColors: Map<String, String>,
    onPick: (String) -> Unit,
    textStyle: TextStyle,
    openMenu: NewComposer.TabKind?,
) {
    Layout(
        modifier = Modifier.fillMaxWidth().testTag(NewComposer.TestIds.TABS),
        content = {
            for (place in places) {
                if (place.menu == null) {
                    PlaceTab(
                        place = place,
                        glyph = place.value?.let(icons::get),
                        color = null,
                        textStyle = textStyle,
                        description = place.label,
                        onClick = { place.value?.let(onPick) },
                    )
                } else {
                    key(place.kind) {
                        PlacePicker(place, tabs, icons, iconColors, onPick, textStyle, initiallyOpen = openMenu == place.kind)
                    }
                }
            }
        },
    ) { measurables, constraints ->
        val gap = PLACE_GAP.roundToPx()
        val height = constraints.maxHeight
        val fixed = measurables.mapIndexed { index, m -> if (places[index].menu == null) m.maxIntrinsicWidth(height) else null }
        val pickers = measurables.filterIndexed { index, _ -> places[index].menu != null }.map { it.maxIntrinsicWidth(height) }
        val room = constraints.maxWidth - fixed.sumOf { it ?: 0 } - gap * (measurables.size - 1).coerceAtLeast(0)
        val widths = pickerWidths(pickers, room).iterator()
        val placeables = measurables.mapIndexed { index, m ->
            m.measure(Constraints.fixedWidth((fixed[index] ?: widths.next()).coerceAtLeast(0)))
        }
        layout(constraints.maxWidth, placeables.maxOfOrNull { it.height } ?: 0) {
            var x = 0
            for (placeable in placeables) {
                placeable.placeRelative(x, 0)
                x += placeable.width + gap
            }
        }
    }
}

/** An agent or device picker: its press only opens the menu. */
@Composable
private fun PlacePicker(
    place: NewComposer.Place,
    tabs: List<NewComposer.Tab>,
    icons: Map<String, String>,
    iconColors: Map<String, String>,
    onPick: (String) -> Unit,
    textStyle: TextStyle,
    initiallyOpen: Boolean,
) {
    val agent = place.kind == NewComposer.TabKind.Agent
    val menu = place.menu.orEmpty()
    var open by remember(initiallyOpen) { mutableStateOf(initiallyOpen) }
    val title = placeTitle(place.kind)
    Box {
        PlaceTab(
            place = place,
            glyph = place.value?.let(icons::get) ?: if (agent) NewComposerGlyphs.AGENT else NewComposerGlyphs.DEVICE,
            color = place.value?.let(iconColors::get),
            textStyle = textStyle,
            description = placeDescription(place),
            chevron = true,
            // An empty menu never opens (the only device went offline).
            enabled = menu.isNotEmpty(),
            onClick = { open = true },
            modifier = Modifier.testTag(if (agent) NewComposer.TestIds.AGENT_PLACE else NewComposer.TestIds.DEVICE_PLACE),
        )
        if (open && menu.isNotEmpty()) {
            val props = remember(place, tabs, icons, iconColors) {
                fieldSelectProps(
                    name = place.kind.wire,
                    label = title,
                    // The tick is the recipient's: an unselected place has none.
                    value = if (place.selected) place.value.orEmpty() else "",
                    options = menu.mapNotNull { value ->
                        tabs.firstOrNull { it.value == value }?.let { FieldOption(it.label, value, icon = icons[value], iconColor = iconColors[value]) }
                    },
                )
            }
            // Out of the place's own width: the sheet is a window of its own.
            Box(Modifier.size(1.dp)) {
                GenUiSelect(
                    surfaceId = "new-composer-${place.kind.wire}-place",
                    props = props,
                    onChange = { value -> if (value.isNotEmpty()) onPick(value) },
                    open = true,
                    hidden = true,
                    onOpenChange = { if (!it) open = false },
                    node = "${place.kind.wire}-place",
                )
            }
        }
    }
}

/** The quiet tab's look (theme recipe `Tabs.tab`, `quiet`), host-drawn. */
@Composable
private fun PlaceTab(
    place: NewComposer.Place,
    glyph: String?,
    color: String?,
    textStyle: TextStyle,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    chevron: Boolean = false,
    enabled: Boolean = true,
) {
    val ink = if (place.selected) DesignTokens.Palette.Foreground else DesignTokens.Palette.MutedForeground
    // The tap area is taller than the pill it holds.
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .height(PLACE_TAP)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null, enabled = enabled, onClick = onClick)
            .clearAndSetSemantics {
                contentDescription = description
                role = if (chevron) Role.DropdownList else Role.Tab
                selected = place.selected
            },
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            modifier = Modifier
                .height(28.dp)
                .background(if (place.selected) PLACE_FILL else Color.Transparent, RoundedCornerShape(9.dp))
                .padding(horizontal = 10.dp),
        ) {
            glyph?.let { ExpIcons.byConcept(it) ?: ExpIcons.byName(it) }?.let { icon ->
                val tint = remember(color, ink) { color?.let { runCatching { inkColor(it) }.getOrNull() } ?: ink }
                Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(16.dp))
            }
            CompositionLocalProvider(LocalDensity provides tabDensity()) {
                Text(
                    place.label,
                    style = textStyle,
                    color = ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
            }
            if (chevron) Icon(ExpIcons.uiChevronDown, contentDescription = null, tint = ink.copy(alpha = 0.8f), modifier = Modifier.size(12.dp))
        }
    }
}

/** Why the picked target cannot take the message (the not-startable note's look). */
@Composable
internal fun NewComposerNotice(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.labelSmall,
        color = DesignTokens.Semantic.Yellow,
        modifier = modifier.semantics { liveRegion = LiveRegionMode.Polite }.testTag("new-composer-notice"),
    )
}

private val PLACE_TEXT = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium)
private val PLACE_GAP = 2.dp
private val PLACE_TAP = 44.dp

/** `$color.ghostHover`. */
private val PLACE_FILL: Color get() = Ink.copy(alpha = 0.055f)
