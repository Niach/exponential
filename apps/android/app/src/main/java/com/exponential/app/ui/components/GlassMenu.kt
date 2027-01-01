package com.exponential.app.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.MenuItemColors
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.PopupProperties
import com.exponential.app.ui.theme.Ink
import kotlinx.coroutines.flow.first
import com.exponential.app.ui.components.picker.LocalInlinePickerSlot
import com.exponential.app.ui.components.picker.LocalPickerPresentation
import com.exponential.app.ui.components.picker.PickerDefaults
import com.exponential.app.ui.components.picker.PickerPresentation
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.TextEmphasis

/**
 * The one glass menu treatment (EXP-332). Android used to ship two different
 * menu looks: stock M3 [DropdownMenu] (surfaceContainer #171717, 4dp radius,
 * drop shadow) at seven call sites, and BlockTextField's hand-rolled `@`/`#`
 * autocomplete popup (surfaceContainerHigh #1F1F22, 8dp radius, 8dp shadow).
 * Both now render from these defaults, so a menu reads like the rest of the
 * app's glass chrome instead of like a different product.
 *
 * The recipe is `Modifier.glassButton(opaque = true)`'s (EXP-165): a menu floats
 * over arbitrary content, where the low-alpha fill alone bleeds through, so the
 * white glass tint is composited over an OPAQUE base — [GlassTokens.OpaqueCardFill],
 * the one shared opaque glass fill, over the design system's own
 * [DesignTokens.Palette.Card]/`Popover` #171717. (GlassSheet's
 * `BackgroundBottom` is deliberately NOT reused: a bottom sheet continues the
 * app gradient where it ends, a menu has no such anchor.)
 *
 * Fill, stroke and radius all come from the CARD rung of the glass ladder — a
 * menu is an elevated container of rows — so the values stay derived from
 * [GlassTokens] rather than forking a second set of numbers.
 */
object GlassMenuDefaults {
    /** 12dp — iOS `UIMenu` is ~13pt; M3's 4dp `extraSmall` reads as a different product. */
    val Shape: Shape = RoundedCornerShape(GlassTokens.GroupRadius)

    /** White .06 over #171717 == opaque #252525 — the shared opaque glass fill (EXP-357). */
    val ContainerColor: Color get() = GlassTokens.OpaqueCardFill

    /** Hairline white .10. The floating bars hand-roll .12; indistinguishable at 0.5dp, so prefer the token. */
    val Border get() = BorderStroke(GlassTokens.Hairline, GlassTokens.StrokeCard)

    /**
     * No shadow, on purpose: separation in this app comes from the opaque fill
     * plus a hairline (BottomNavBar, IssueDetailBottomBar, the IssueListScreen
     * selection bar), never from elevation — and a black M3 shadow is nearly
     * invisible on a near-black theme anyway. Flip here if a menu ever needs
     * lifting off its backdrop.
     */
    val ShadowElevation = 0.dp

    /** M3's tonal overlay only applies when the color IS `colorScheme.surface`; keep it off explicitly. */
    val TonalElevation = 0.dp

    /** GlassSheetRow's label color. */
    val TextColor: Color get() = Ink.copy(alpha = 0.9f)

    val IconColor: Color get() = Ink.copy(alpha = TextEmphasis.Secondary)

    private val DisabledColor: Color get() = Ink.copy(alpha = TextEmphasis.Quaternary)

    /** Hairline between groups of menu items — the same white .06 every other divider in the app uses. */
    val DividerColor: Color get() = GlassTokens.StrokeRow

    /**
     * 16dp, applied centrally by [GlassMenuItem] (EXP-687). M3's `DropdownMenuItem`
     * hands its icon slot the stock 24dp `LocalContentColor`/size, which reads a
     * whole rung heavier than the 16pt/px menu glyphs iOS and web draw. An
     * `Icon(ImageVector)` scales to its constraints, so boxing the slot shrinks
     * every menu icon in the app without touching a single call site.
     */
    val IconSize = 16.dp

    @Composable
    fun itemColors(): MenuItemColors = MenuDefaults.itemColors(
        textColor = TextColor,
        leadingIconColor = IconColor,
        trailingIconColor = IconColor,
        disabledTextColor = DisabledColor,
        disabledLeadingIconColor = DisabledColor,
        disabledTrailingIconColor = DisabledColor,
    )

    @Composable
    fun destructiveItemColors(): MenuItemColors = MenuDefaults.itemColors(
        textColor = MaterialTheme.colorScheme.error,
        leadingIconColor = MaterialTheme.colorScheme.error,
        trailingIconColor = MaterialTheme.colorScheme.error,
        disabledTextColor = DisabledColor,
        disabledLeadingIconColor = DisabledColor,
        disabledTrailingIconColor = DisabledColor,
    )
}

private val DefaultMenuPopupProperties = PopupProperties(focusable = true)

/**
 * [DropdownMenu] in the glass idiom. A drop-in for material3's — every parameter
 * a call site uses is forwarded, notably [properties] (the markdown toolbar's
 * attach menu MUST stay `focusable = false`, or the popup takes focus, drops the
 * IME, and tears its own menu out of composition) and [offset] / [scrollState].
 *
 * M3's enter/exit scale+fade, anchor positioning, edge flipping, outside-tap
 * dismissal and a11y semantics all live in `DropdownMenuContent` and are
 * untouched by the styling parameters, so they are preserved.
 */
@Composable
fun GlassDropdownMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    offset: DpOffset = DpOffset(0.dp, 0.dp),
    scrollState: ScrollState = rememberScrollState(),
    properties: PopupProperties = DefaultMenuPopupProperties,
    content: @Composable ColumnScope.() -> Unit,
) {
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismissRequest,
        modifier = modifier,
        offset = offset,
        scrollState = scrollState,
        properties = properties,
        shape = GlassMenuDefaults.Shape,
        containerColor = GlassMenuDefaults.ContainerColor,
        tonalElevation = GlassMenuDefaults.TonalElevation,
        shadowElevation = GlassMenuDefaults.ShadowElevation,
        border = GlassMenuDefaults.Border,
        content = content,
    )
}

/**
 * N-6 + N-14 — a menu where THE HOST DECIDES (`picker-presentation.json`):
 * on a page it is [GlassDropdownMenu]; inside a sheet (the Dock sheet, any
 * [GlassSheet]) its rows open INLINE, no surface: into the row host's slot
 * ([LocalInlinePickerSlot], under the whole row, as wide as it) or, outside
 * one, right here in the host's flow. A pick folds it; the trigger is the
 * caller's and never changes.
 */
@Composable
fun GlassHostMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val inline = LocalPickerPresentation.current == PickerPresentation.Inline
    if (!inline) {
        GlassDropdownMenu(expanded = expanded, onDismissRequest = onDismissRequest, modifier = modifier, content = content)
        return
    }
    if (!expanded) return
    val rows: @Composable () -> Unit = {
        Column(modifier = modifier.fillMaxWidth().heightIn(max = PickerDefaults.InlineMaxHeight), content = content)
    }
    val slot = LocalInlinePickerSlot.current
    if (slot == null) {
        rows()
        return
    }
    val key = remember { Any() }
    val latestRows = rememberUpdatedState(rows)
    val latestDismiss = rememberUpdatedState(onDismissRequest)
    DisposableEffect(slot, key) {
        slot.claim(key) { latestRows.value() }
        onDispose { slot.release(key) }
    }
    // Another picker took the slot: this menu folds.
    LaunchedEffect(slot, key) {
        snapshotFlow { slot.isShowing(key) }.first { !it }
        latestDismiss.value()
    }
}

/**
 * One row of a [GlassDropdownMenu]. Mirrors [DropdownMenuItem]'s slot API so a
 * call site is a rename, and folds in the glass content colors. [destructive]
 * replaces the `Text("Delete", color = colorScheme.error)` the delete/remove
 * items used to hand-roll — it also tints the leading icon, which the manual
 * form never did.
 *
 * M3 pins items at `minHeight = 48.dp` with 12dp horizontal padding — already
 * past the glass 44dp touch target, and equal to [GlassTokens.RowPaddingH] — so
 * the metrics are deliberately left at their defaults.
 */
@Composable
fun GlassMenuItem(
    text: @Composable () -> Unit,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    leadingIcon: (@Composable () -> Unit)? = null,
    trailingIcon: (@Composable () -> Unit)? = null,
    enabled: Boolean = true,
    destructive: Boolean = false,
    /** #EXP-1611: a trailing that sizes itself (a row's muted value + the
     *  submenu chevron), never boxed to the icon slot; wins over [trailingIcon]. */
    trailing: (@Composable () -> Unit)? = null,
) {
    DropdownMenuItem(
        // M3 sets the label in labelLarge (14/20 Medium); the tokens' menu row
        // is the regular weight (web `text-sm`, iOS, the IDE).
        text = { ProvideTextStyle(LocalTextStyle.current.copy(fontWeight = FontWeight.Normal), text) },
        onClick = onClick,
        modifier = modifier,
        leadingIcon = if (leadingIcon == null) null else ({ MenuIconSlot(leadingIcon) }),
        trailingIcon = trailing ?: if (trailingIcon == null) null else ({ MenuIconSlot(trailingIcon) }),
        enabled = enabled,
        colors = if (destructive) {
            GlassMenuDefaults.destructiveItemColors()
        } else {
            GlassMenuDefaults.itemColors()
        },
    )
}

/** Pins a menu item's icon slot to [GlassMenuDefaults.IconSize] (EXP-687). */
@Composable
private fun MenuIconSlot(content: @Composable () -> Unit) {
    Box(
        modifier = Modifier.size(GlassMenuDefaults.IconSize),
        contentAlignment = Alignment.Center,
    ) {
        content()
    }
}

/**
 * The [GlassDropdownMenu] container as a bare surface, for menus that must
 * hand-roll their own `Popup` — BlockTextField's `@`/`#` autocomplete needs a
 * custom `PopupPositionProvider` (it tracks the caret rect above/below the IME)
 * that [DropdownMenu] gives no way to supply. Same fill, stroke and radius, so
 * the two menu families cannot drift apart again.
 */
@Composable
fun GlassMenuSurface(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Surface(
        modifier = modifier,
        shape = GlassMenuDefaults.Shape,
        color = GlassMenuDefaults.ContainerColor,
        contentColor = GlassMenuDefaults.TextColor,
        tonalElevation = GlassMenuDefaults.TonalElevation,
        shadowElevation = GlassMenuDefaults.ShadowElevation,
        border = GlassMenuDefaults.Border,
        content = content,
    )
}
