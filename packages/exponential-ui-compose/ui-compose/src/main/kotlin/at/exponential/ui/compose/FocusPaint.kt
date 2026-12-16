package at.exponential.ui.compose

import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import at.exponential.ui.json.str
import at.exponential.ui.model.NodeInfo
import at.exponential.ui.model.SurfaceModel
import at.exponential.ui.primitives.parseHexColor
import at.exponential.ui.theme.FocusFrame
import at.exponential.ui.theme.FocusOrigin
import at.exponential.ui.theme.FocusTarget
import at.exponential.ui.theme.PaintStyle
import at.exponential.ui.theme.activeMarker
import at.exponential.ui.theme.focusOutline
import at.exponential.ui.theme.opaqueThemeHex
import kotlin.math.max

/** #EDE-301: what the focus recipe calls this node. */
internal fun focusTarget(node: NodeInfo, model: SurfaceModel): FocusTarget = when {
    isRowRoot(node, model) -> FocusTarget.Row
    node.component == "Button" && node.part == null -> if (node.props.str("variant") == "destructive") FocusTarget.ButtonDestructive else FocusTarget.Button
    node.isTextField -> FocusTarget.Field
    else -> FocusTarget.Box
}

/**
 * How the node's focus arrived: `focus-visible` (Tab, an arrow) or a host
 * FORCED `focus` (its own key or a dotted prefix: an Input's key covers its
 * field) = the keyboard.
 */
internal fun focusOrigin(node: NodeInfo, model: SurfaceModel): FocusOrigin? {
    val forced = model.forcedStatesOf(node.id)
    return when {
        "focus-visible" in node.states || "focus" in forced || "focus-visible" in forced -> FocusOrigin.Keyboard
        "focus" in node.states -> FocusOrigin.Pointer
        else -> null
    }
}

/** The surface asks for more contrast (its setting, or the system's when it follows it). */
internal val SurfaceModel.highContrast: Boolean
    get() = settings.contrast == "high" || (settings.contrast == "system" && environment.systemHighContrast)

/** A theme colour of the recipe, opaque over the theme's `background` (fixtures/focus-ring.json). */
internal fun SurfaceModel.focusColor(token: String): Color? = focusHex(token)?.let(::parseHexColor)

/** [focusColor] as `#rrggbb` (the contrast overlay applied: [SurfaceModel.effectiveTheme]). */
internal fun SurfaceModel.focusHex(token: String): String? {
    val t = effectiveTheme ?: return null
    return opaqueThemeHex(t.colorHex(token, mode) ?: return null, t.colorHex("background", mode))
}

/**
 * #EDE-301: the keyboard focus outline (outside the box, a list row: inside, over everything the
 * node paints) and a selected Row's leading marker (inside the row, clipped
 * to its corners). Placed OUTSIDE the node's own clip.
 */
internal fun Modifier.focusRecipe(node: NodeInfo, model: SurfaceModel, style: PaintStyle, sizeDp: Size): Modifier {
    val target = focusTarget(node, model)
    val box = FocusFrame(0f, 0f, sizeDp.width, sizeDp.height)
    val radius = clampedCorners(style, sizeDp)
    // Only a focus stop rings (a forced `focus` on an Input also marks its root, which takes no focus).
    val stop = node.isFocusable || node.isTextField || node.isPickerTrigger
    val outline = if (stop) focusOutline(target, focusOrigin(node, model), model.highContrast, box, radius.maxOrNull() ?: 0f) else null
    val marker = activeMarker(target, node.selected || node.accessibility?.get("selected")?.bool == true, model.direction == "rtl", box)
    if (outline == null && marker == null) return this
    val outlineColor = outline?.let { model.focusColor(it.token) }
    val markerColor = marker?.let { model.focusColor(it.token) }
    if (outlineColor == null && markerColor == null) return this
    return drawWithContent {
        drawContent()
        val d = density
        if (marker != null && markerColor != null) {
            val c = radius.map { it * d }
            val shape = Path().apply {
                addRoundRect(RoundRect(0f, 0f, size.width, size.height, CornerRadius(c[0]), CornerRadius(c[1]), CornerRadius(c[2]), CornerRadius(c[3])))
            }
            clipPath(shape) {
                drawRect(markerColor, Offset(marker.frame.x * d, marker.frame.y * d), Size(marker.frame.width * d, marker.frame.height * d))
            }
        }
        if (outline != null && outlineColor != null) {
            val f = outline.frame
            val s = outline.strokeWidth * d
            // The box sits at 0,0: the outline's reach (offset + width) = -f.x. Each
            // corner = its own radius + the reach (square stays square), at the
            // stroke's centre line.
            val reach = -f.x
            val half = s / 2f
            val corner = { r: Float -> CornerRadius(if (r > 0f) max(0f, (r + reach) * d - half) else 0f) }
            val path = Path().apply {
                addRoundRect(
                    RoundRect(
                        f.x * d + half, f.y * d + half, (f.x + f.width) * d - half, (f.y + f.height) * d - half,
                        corner(radius[0]), corner(radius[1]), corner(radius[2]), corner(radius[3]),
                    ),
                )
            }
            drawPath(path, outlineColor, style = Stroke(width = s))
        }
    }
}
