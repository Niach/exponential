package com.exponential.app.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2696 (Danny's rule): every app-built tab bar is THE genUI Tabs (core
// catalog `Tabs`, header row only), painted by the shared surface like the
// New composer's. ONE composable, so the call sites only say which tabs,
// which one is picked and the variant.

/** genUI's `tabsVariant`s. */
object GenUiTabsVariant {
    const val PILL = "pill"
    const val STRIP = "strip"
    const val QUIET = "quiet"
}

/** One header: [icon] a genUI registry name (or concept), [iconColor] a
 *  `#rrggbb` tinting only the icon, [count] the muted number after the
 *  label (null = none), [separatorBefore] a divider before it (a new
 *  group). A [disabled] tab stays in the row but never selects. */
data class GenUiTab(
    val value: String,
    val label: String,
    val icon: String? = null,
    val iconColor: String? = null,
    val count: Int? = null,
    val separatorBefore: Boolean = false,
    val disabled: Boolean = false,
)

private const val TAB_CHANGE = "genui-tabs-change"

/** The Tabs node (no children: the header row only). */
internal fun genUiTabsNode(
    id: String,
    tabs: List<GenUiTab>,
    selected: String,
    variant: String,
    fill: Boolean,
): JsonObject = buildJsonObject {
    put("id", id)
    put("component", "Tabs")
    putJsonObject("props") {
        put("variant", variant)
        if (fill) put("fill", true)
        put("value", selected)
        put(
            "tabs",
            JsonArray(
                tabs.map { tab ->
                    buildJsonObject {
                        put("label", tab.label)
                        put("value", tab.value)
                        tab.icon?.let { put("icon", it) }
                        tab.iconColor?.let { put("iconColor", it) }
                        tab.count?.let { put("count", it) }
                        if (tab.separatorBefore) put("separatorBefore", true)
                        // genUI `tab.disabled`: muted, refuses presses.
                        if (tab.disabled) put("disabled", true)
                    }
                },
            ),
        )
    }
    putJsonObject("on") { putJsonObject("change") { putJsonObject("event") { put("name", TAB_CHANGE) } } }
}

/** #EXP-3011: genUI's tabs have a fixed height, so their labels grow with
 *  the text size only as far as a line still fits in it (iOS
 *  `tabTextSize`). [narrow]: tabs sharing a phone's width in three or more
 *  keep their size, a larger label would be cut short. */
internal fun tabFontScale(fontScale: Float, narrow: Boolean = false): Float = fontScale.coerceAtMost(if (narrow) 1f else 1.3f)

/** The density a tab's label is drawn and measured in. */
@Composable
internal fun tabDensity(narrow: Boolean = false): Density {
    val outer = LocalDensity.current
    return remember(outer.density, outer.fontScale, narrow) { Density(outer.density, tabFontScale(outer.fontScale, narrow)) }
}

/** What the surface shows vs. what the app picked (the core keeps a pressed
 *  tab as its own state, so an outside change needs a fresh surface). */
private class TabsSync(var shown: String, var generation: Int)

/**
 * THE app tab bar: genUI Tabs over [tabs], [selected] controlled by the
 * caller ([onSelect] gets each pick). [fill] = the headers span the width
 * (equal segments); otherwise each hugs its label. [modifier] carries the
 * row's test tag: the tabs themselves are `Role.Tab` nodes named by label.
 */
@Composable
fun GenUiTabsBar(
    tabs: List<GenUiTab>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    variant: String = GenUiTabsVariant.PILL,
    fill: Boolean = false,
    surfaceId: String = "app-tabs",
    /** #EXP-2974: each painted tab's frame (dp, tab order) by its label. */
    onPainted: ((List<Pair<String, androidx.compose.ui.geometry.Rect>>) -> Unit)? = null,
) {
    if (tabs.isEmpty()) return
    val sync = remember { TabsSync(selected, 0) }
    // A refused pick (a disabled tab) repaints the app's selection.
    var refused by remember { mutableIntStateOf(0) }
    if (selected != sync.shown) {
        sync.shown = selected
        sync.generation++
    }
    val tree = remember(tabs, selected, variant, fill) { genUiTabsNode("tabs", tabs, selected, variant, fill) }
    val latestTabs = rememberUpdatedState(tabs)
    val pick = rememberUpdatedState(onSelect)
    val surface = "$surfaceId-${sync.generation}-$refused"
    val handle = remember { CiSurfaceHandle() }
    if (onPainted != null) {
        val painted = rememberUpdatedState(onPainted)
        LaunchedEffect(surface, tabs) {
            val model = handle.model ?: return@LaunchedEffect
            // Read by the painted label, never by the host's list: a new tab
            // list reaches the surface after its host.
            snapshotFlow {
                generateSequence(0) { it + 1 }.map { model.indexOf("tabs.tab.$it") }.takeWhile { it != null }.mapNotNull { index ->
                    val label = model.node(index!!)?.props?.get("text")?.string ?: return@mapNotNull null
                    (label to model.frame(index)).takeIf { it.second.width > 0f }
                }.toList()
            }.collect { frames -> if (frames.isNotEmpty()) painted.value(frames) }
        }
    }
    CompositionLocalProvider(LocalDensity provides tabDensity(narrow = fill && tabs.size > 2)) {
        CiSurface(
            surfaceId = surface,
            tree = tree,
            handle = handle,
            modifier = modifier,
            onAction = { name, _, payload ->
                if (name != TAB_CHANGE) return@CiSurface
                val value = (payload?.get("value") as? JsonPrimitive)?.content ?: return@CiSurface
                if (latestTabs.value.firstOrNull { it.value == value }?.disabled == true) {
                    refused++
                    return@CiSurface
                }
                sync.shown = value
                pick.value(value)
            },
        )
    }
}

/** [GenUiTabsBar] over typed options ([key] = each option's wire value). */
@Composable
fun <T> GenUiTabsBar(
    options: List<T>,
    selected: T,
    label: (T) -> String,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
    key: (T) -> String = { it.toString() },
    count: (T) -> Int? = { null },
    icon: (T) -> String? = { null },
    iconColor: (T) -> String? = { null },
    disabled: (T) -> Boolean = { false },
    variant: String = GenUiTabsVariant.PILL,
    fill: Boolean = false,
    surfaceId: String = "app-tabs",
) {
    val tabs = options.map { GenUiTab(key(it), label(it), icon(it), iconColor(it), count(it), disabled = disabled(it)) }
    val latest = rememberUpdatedState(options)
    GenUiTabsBar(
        tabs = tabs,
        selected = key(selected),
        onSelect = { value -> latest.value.firstOrNull { key(it) == value }?.let(onSelect) },
        modifier = modifier,
        variant = variant,
        fill = fill,
        surfaceId = surfaceId,
    )
}
