package com.exponential.app.ui.components

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import at.exponential.ui.model.press
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.Motion
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2625 / #EXP-2628: THE genUI Select ×4 as an app host. ONE surface
// holding a Select node whose props a pure builder made (the scope picker's
// `ScopePicker.selectProps`, an issue property's `IssuePropertySelect`): the
// core paints the button trigger, the phone bottom sheet (title, search past
// 8, presets, Done); the host only maps `change {value}` back. Every app
// picker that is a Select mounts this, never a hand-built list.

private const val CHANGE = "select-change"

/**
 * One genUI Select over [props] (the node's props as a builder made them).
 * [onChange] gets the picked value; a `multiple` pick arrives as the comma
 * list (the builders' wire form). [open] opens it from the host (a chip, a
 * row, a menu entry); [hidden] = no trigger of its own: the host draws the
 * chip/row (or nothing, a menu item) and the sheet alone shows. [flash]
 * counts cues that rang the trigger in the accent for [flashMs].
 * [onOpenChange] reports the sheet opening / closing. [node] = the Select
 * node's id (its trigger is `<node>.trigger`).
 */
@Composable
fun GenUiSelect(
    surfaceId: String,
    props: JsonObject,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    open: Boolean = false,
    hidden: Boolean = false,
    onOpenChange: (Boolean) -> Unit = {},
    flash: Int = 0,
    flashMs: Long = 2400L,
    description: String? = null,
    node: String = "select",
) {
    val trigger = "$node.trigger"
    val tree = remember(props, enabled, node) {
        val multiple = (props["multiple"] as? JsonPrimitive)?.boolean == true
        // A multiple value mounts as the list (the core reads it joined; Compose's own picker by item).
        val mounted = if (!multiple) props else JsonObject(
            props + ("value" to JsonArray(props.getValue("value").jsonPrimitive.content.split(',').filter { it.isNotEmpty() }.map(::JsonPrimitive))),
        )
        val select = buildJsonObject {
            put("id", node)
            put("component", "Select")
            put("props", JsonObject(mounted + listOfNotNull(if (enabled) null else "disabled" to JsonPrimitive(true))))
            putJsonObject("on") { putJsonObject("change") { putJsonObject("event") { put("name", CHANGE) } } }
        }
        // The trigger hugs its text: a start-packed row never stretches it to the slot.
        buildJsonObject {
            put("id", "root")
            put("component", "Box")
            putJsonObject("style") {
                put("display", "flex")
                put("flexDirection", "row")
                put("alignItems", "center")
                put("justifyContent", "flex-start")
            }
            put("children", JsonArray(listOf(select)))
        }
    }
    val latest = rememberUpdatedState(onChange)
    val opened = rememberUpdatedState(onOpenChange)
    val handle = remember { CiSurfaceHandle() }
    // The trigger hugs its value: the surface takes the trigger's width once laid out.
    // New props (a value resolved after the first layout) measure afresh:
    // a pinned narrow hug would never let a longer value grow back.
    var hug by remember(props) { mutableFloatStateOf(0f) }
    var measured by remember { mutableStateOf(false) }
    LaunchedEffect(handle, props) {
        val model = handle.model ?: return@LaunchedEffect
        val width = {
            val index = model.indexOf(trigger)
            if (index == null) 0f else model.frame(index).width
        }
        // After a props change, the frame laid out for the OLD props is no
        // answer for the new ones: let the unpinned surface lay out first.
        if (measured) repeat(2) { androidx.compose.runtime.withFrameNanos { } }
        measured = true
        snapshotFlow { width() }.distinctUntilChanged().collect { if (it > 0f) hug = it }
    }
    LaunchedEffect(handle) {
        val model = handle.model ?: return@LaunchedEffect
        snapshotFlow { model.layers.any { it.owner == node } }
            .distinctUntilChanged()
            .drop(1) // the closed start is no change
            .collect { opened.value(it) }
    }
    LaunchedEffect(open) {
        val model = handle.model ?: return@LaunchedEffect
        if (open && model.layers.none { it.owner == node }) model.press(trigger)
    }
    var flashing by remember { mutableStateOf(false) }
    var flashed by remember { mutableIntStateOf(flash) }
    LaunchedEffect(flash) {
        if (flash == flashed) return@LaunchedEffect
        flashed = flash
        flashing = true
        try {
            delay(flashMs)
        } finally {
            flashing = false
        }
    }
    val accent by animateFloatAsState(if (flashing) 1f else 0f, Motion.slow(), label = "select-flash")
    val surface = @Composable { m: Modifier ->
        CiSurface(
            surfaceId = surfaceId,
            tree = tree,
            handle = handle,
            modifier = m,
            onAction = { name, _, payload ->
                if (name != CHANGE) return@CiSurface
                val raw = when (val v = payload?.get("value")) {
                    is JsonArray -> v.joinToString(",") { it.jsonPrimitive.content }
                    is JsonPrimitive -> v.content
                    else -> ""
                }
                latest.value(raw)
            },
        )
    }
    if (hidden) {
        // The sheet is a window of its own: the host keeps a 1 dp phone-width anchor.
        Box(modifier.size(1.dp).alpha(0f).clipToBounds()) { surface(Modifier) }
        return
    }
    surface(
        modifier
            .then(if (hug > 0f) Modifier.width(hug.dp) else Modifier)
            .border(1.dp, DesignTokens.Palette.PrimaryForeground.copy(alpha = accent), RoundedCornerShape(8.dp))
            .then(if (description == null) Modifier else Modifier.semantics { contentDescription = description }),
    )
}
