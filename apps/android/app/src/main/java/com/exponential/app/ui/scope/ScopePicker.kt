package com.exponential.app.ui.scope

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import at.exponential.ui.model.press
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.ci.CiSurface
import com.exponential.app.ui.ci.CiSurfaceHandle
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject

// #EXP-2249 (scope-picker.json): THE ScopePicker, one control for every place
// a team, or a team › board, is chosen. #EXP-2625 (`select`): it IS the genUI
// Select ×4: ONE surface holding the node `ScopePicker.selectProps` builds
// (its button trigger, the phone bottom sheet with presets, avatars, search
// past 8 and Done painted by the core); its `change {value}` maps through
// `ScopePicker.selectChange`. The model (recents, default resolution) stays
// the pure `domain/ScopePicker`.

private const val NODE = "scope"
private const val TRIGGER = "$NODE.trigger"
private const val CHANGE = "scope-change"

/**
 * The scope pick. [flash] counts the cues that moved the value: each rings
 * the trigger in the accent for a moment; [hint] (the resolved default's
 * reason, [ScopePicker.REASON_HINTS]) reads muted beside it. Multi
 * ([multi], #EXP-2321) = the Assistant's teams: [locked] never unchecks,
 * [current] is the `Only <team>` preset's team. [open] opens it from the
 * host (a row, a menu entry); [hidden] = no trigger of its own (the sheet
 * alone, a menu's Move). [onOpenChange] reports the sheet opening / closing.
 */
@Composable
fun ScopeSelect(
    source: ScopeSource,
    mode: ScopePicker.Mode,
    value: ScopePicker.Value,
    onChange: (ScopePicker.Value) -> Unit,
    modifier: Modifier = Modifier,
    multi: Boolean = false,
    locked: String? = null,
    current: String? = null,
    enabled: Boolean = true,
    flash: Int = 0,
    hint: String? = null,
    description: String? = null,
    open: Boolean = false,
    hidden: Boolean = false,
    onOpenChange: (Boolean) -> Unit = {},
) {
    val tree = remember(source, mode, value, multi, current, enabled) {
        val node = ScopePicker.selectProps(source.world, mode, value, multi, current, source.teamIcons)
        // A multiple value mounts as the list (the core reads it joined; Compose's own picker by item).
        val props = if (!multi) node else JsonObject(
            node + ("value" to JsonArray(node.getValue("value").jsonPrimitive.content.split(',').filter { it.isNotEmpty() }.map(::JsonPrimitive))),
        )
        val select = buildJsonObject {
            put("id", NODE)
            put("component", "Select")
            put("props", JsonObject(props + listOfNotNull(if (enabled) null else "disabled" to JsonPrimitive(true))))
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
    var hug by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(handle) {
        val model = handle.model ?: return@LaunchedEffect
        launchHug(model) { hug = it }
    }
    LaunchedEffect(handle) {
        val model = handle.model ?: return@LaunchedEffect
        snapshotFlow { model.layers.any { it.owner == NODE } }
            .distinctUntilChanged()
            .drop(1) // the closed start is no change
            .collect { opened.value(it) }
    }
    LaunchedEffect(open) {
        val model = handle.model ?: return@LaunchedEffect
        if (open && model.layers.none { it.owner == NODE }) model.press(TRIGGER)
    }
    var flashing by remember { mutableStateOf(false) }
    var flashed by remember { mutableIntStateOf(flash) }
    LaunchedEffect(flash) {
        if (flash == flashed) return@LaunchedEffect
        flashed = flash
        flashing = true
        try {
            delay(ScopePicker.FLASH_MS)
        } finally {
            flashing = false
        }
    }
    val accent by animateFloatAsState(if (flashing) 1f else 0f, Motion.slow(), label = "scope-flash")
    val surface = @Composable { m: Modifier ->
        CiSurface(
            surfaceId = "scope-select",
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
                latest.value(ScopePicker.selectChange(source.world, mode, raw, multi, locked))
            },
        )
    }
    if (hidden) {
        // The sheet is a window of its own: the host keeps a 1 dp phone-width anchor.
        Box(modifier.size(1.dp).alpha(0f).clipToBounds()) { surface(Modifier) }
        return
    }
    Row(
        modifier = modifier.testTag(ScopePicker.TEST_ID_PILL),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        surface(
            (if (hug > 0f) Modifier.width(hug.dp) else Modifier)
                .border(1.dp, DesignTokens.Palette.PrimaryForeground.copy(alpha = accent), RoundedCornerShape(8.dp))
                .then(if (description == null) Modifier else Modifier.semantics { contentDescription = description }),
        )
        hint?.let { text ->
            Text(
                text,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Reports the trigger's laid-out width (dp) whenever it changes. */
private suspend fun launchHug(model: at.exponential.ui.model.SurfaceModel, set: (Float) -> Unit) {
    snapshotFlow {
        val index = model.indexOf(TRIGGER)
        if (index == null) 0f else model.frame(index).width
    }.distinctUntilChanged().collect { if (it > 0f) set(it) }
}

/** The reason hint of a resolved default while it is still the value (single picks). */
fun scopeHint(resolved: ScopePicker.Default?, value: ScopePicker.Value): String? =
    resolved?.reason
        ?.takeIf { resolved.teamId == value.teamId && resolved.boardId == value.boardId }
        ?.let { ScopePicker.REASON_HINTS[it] }

/** A value's lead for a pill or row: the board's glyph, else the team's mark. */
@Composable
fun ScopeValueLead(source: ScopeSource, teamId: String?, boardId: String?, size: androidx.compose.ui.unit.Dp) {
    val board = boardId?.let { source.boards[it] }
    when {
        board != null -> com.exponential.app.ui.components.BoardIcon(board, size = size)
        else -> com.exponential.app.ui.components.TeamAvatar(teamId?.let { source.teamIcons[it] }, size = size)
    }
}
