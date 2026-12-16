package at.exponential.ui.theme

import kotlin.math.roundToInt

/**
 * #EDE-301: THE keyboard-focus look every genUI renderer paints, the Compose
 * mirror of `packages/exponential-ui/src/focus-recipe.ts` (locked by
 * `fixtures/focus-ring.json`, the `focus-ring` conformance suite).
 *
 * The OUTLINE is [WIDTH] dp solid, [OFFSET] dp OUTSIDE the box, following
 * its corners (outer radius = box radius + offset + width; square stays
 * square), only for KEYBOARD focus (`InputMode.Keyboard`): a touch, a
 * programmatic focus or an autofocus never rings. Colour = the theme's
 * `ring` (a destructive Button: `destructive`); high contrast = [CONTRAST_WIDTH]
 * dp of `foreground`. A list Row's outline sits INSIDE its edge (a
 * scroller clips outside paint). A SELECTED Row root gets the active marker, a
 * [MARKER_WIDTH] dp `primary` bar on its leading edge (right in rtl), full
 * height, inside the row, separate from focus. Width and offset are these
 * constants, never theme tokens: tokens set colour only.
 */
object FocusRecipe {
    const val WIDTH = 1f
    const val OFFSET = 1f
    const val CONTRAST_WIDTH = 2f
    const val MARKER_WIDTH = 3f
    const val COLOR = "ring"
    const val DESTRUCTIVE_COLOR = "destructive"
    const val CONTRAST_COLOR = "foreground"
    const val MARKER_COLOR = "primary"
}

enum class FocusOrigin(val wire: String) {
    Keyboard("keyboard"), Pointer("pointer"), Autofocus("autofocus"), Program("program");

    companion object {
        fun of(wire: String?): FocusOrigin? = entries.firstOrNull { it.wire == wire }
    }
}

enum class FocusTarget(val wire: String) {
    Box("box"), Button("button"), ButtonDestructive("buttonDestructive"), Field("field"), Row("row");

    companion object {
        fun of(wire: String?): FocusTarget? = entries.firstOrNull { it.wire == wire }
    }
}

/** A box in dp (x, y = its top-left). */
data class FocusFrame(val x: Float, val y: Float, val width: Float, val height: Float)

/** The outline's OUTER edge, its outer corner radius (0 = square), stroke width and colour token. */
data class FocusOutline(val frame: FocusFrame, val radius: Float, val strokeWidth: Float, val token: String)

/** A selected row's leading bar and its colour token. */
data class ActiveMarker(val frame: FocusFrame, val token: String)

/** The outline a focused control paints; null = none (not focused, or not by the keyboard). */
fun focusOutline(target: FocusTarget, origin: FocusOrigin?, highContrast: Boolean, frame: FocusFrame, radius: Float): FocusOutline? {
    if (origin != FocusOrigin.Keyboard) return null
    val stroke = if (highContrast) FocusRecipe.CONTRAST_WIDTH else FocusRecipe.WIDTH
    // A list row sits in a scroller that clips outside paint: its outline is
    // drawn INSIDE its edge (outer edge = the row's box).
    val reach = if (target == FocusTarget.Row) 0f else FocusRecipe.OFFSET + stroke
    val token = when {
        highContrast -> FocusRecipe.CONTRAST_COLOR
        target == FocusTarget.ButtonDestructive -> FocusRecipe.DESTRUCTIVE_COLOR
        else -> FocusRecipe.COLOR
    }
    return FocusOutline(
        FocusFrame(frame.x - reach, frame.y - reach, frame.width + 2 * reach, frame.height + 2 * reach),
        if (radius > 0f) radius + reach else 0f,
        stroke,
        token,
    )
}

/** A selected Row root's leading bar; null = none (not a row, not selected). */
fun activeMarker(target: FocusTarget, selected: Boolean, rtl: Boolean, frame: FocusFrame): ActiveMarker? {
    if (target != FocusTarget.Row || !selected) return null
    val w = FocusRecipe.MARKER_WIDTH
    return ActiveMarker(FocusFrame(if (rtl) frame.x + frame.width - w else frame.x, frame.y, w, frame.height), FocusRecipe.MARKER_COLOR)
}

/**
 * A theme colour made opaque over the theme's `background` (`#rrggbb`), as
 * `src/focus-ring.ts` `opaqueThemeColor`: the outline and the marker paint
 * this, so an alpha token reads the same on any fill.
 */
fun opaqueThemeHex(token: String, background: String?): String? {
    fun channels(hex: String?): DoubleArray? {
        val s = hex?.trim()?.removePrefix("#") ?: return null
        if (s.length != 6 && s.length != 8) return null
        val v = (0 until s.length / 2).map { s.substring(it * 2, it * 2 + 2).toIntOrNull(16) ?: return null }
        return doubleArrayOf(v[0].toDouble(), v[1].toDouble(), v[2].toDouble(), if (v.size == 4) v[3] / 255.0 else 1.0)
    }
    val top = channels(token) ?: return null
    val ground = channels(background) ?: doubleArrayOf(255.0, 255.0, 255.0, 1.0)
    val a = top[3]
    return "#" + (0..2).joinToString("") { i ->
        (top[i] * a + ground[i] * (1 - a)).roundToInt().coerceIn(0, 255).toString(16).padStart(2, '0')
    }
}
