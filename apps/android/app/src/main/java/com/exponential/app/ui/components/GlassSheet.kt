package com.exponential.app.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import at.exponential.ui.compose.sheetListScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import com.exponential.app.ui.components.picker.PickerPresentation
import com.exponential.app.ui.components.picker.LocalPickerPresentation
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.GlassTokens
import com.exponential.app.ui.theme.Ink
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.launch

/** How tall a [GlassSheet] presents (EXP-687). */
enum class SheetHeight {
    /**
     * Wraps its content, capped at [GlassSheetDefaults.FittedMaxHeightFraction]
     * of the screen — every picker, the label editor, New board, Add repository.
     */
    Fitted,

    /** Fills the screen below the status bar — Start coding, New action, the diff. */
    Full,
}

/**
 * The one primary action a sheet may pin to its bottom edge (EXP-687). Never a
 * toolbar/top-right button: a phone sheet's reachable corner is the bottom one,
 * and one shape for "the button that commits this sheet" is the whole point.
 */
class SheetPrimaryAction(
    val label: String,
    val onClick: () -> Unit,
    val enabled: Boolean = true,
    val loading: Boolean = false,
    val icon: ImageVector? = null,
    /** The button's test tag (a fixture-pinned id, e.g. `agent-composer-implement`). */
    val testTag: String? = null,
    /** #EXP-2999: a muted word beside the button (what it leaves out). */
    val note: String? = null,
    val noteTestTag: String? = null,
)

/**
 * The pinned values of the shared sheet chrome, JVM-testable like
 * [GlassMenuDefaults] and pinned by `GlassSheetDefaultsTest`. iOS mirrors these
 * in `GlassSheetTokens` — the two must not drift.
 */
object GlassSheetDefaults {
    /** Opaque #18181B: the sheet continues the app gradient where it ends. */
    val ContainerColor: Color get() = GlassTokens.BackgroundBottom

    /** 24dp top corners — the `xl3` rung, iOS `GlassSheetTokens.cornerRadius`, web `rounded-t-3xl`. M3's default is 28. */
    val CornerRadius = DesignTokens.Radius.Xl3

    /** A fitted sheet never eats more than 85 % of the screen — the cross-platform cap. */
    const val FittedMaxHeightFraction = 0.85f

    /** The drag handle is the ONLY dismiss affordance a sheet advertises (no ✕, no Cancel). */
    val DragHandleColor: Color get() = Ink.copy(alpha = TextEmphasis.Quaternary)

    val TitleColor: Color get() = Ink.copy(alpha = 0.9f)

    /** [GlassSheetRow]'s gutter, so a title lines up with the rows beneath it. */
    val HorizontalPadding = 20.dp
}

/**
 * The ONE bottom-sheet shell (EXP-240, reshaped by EXP-687): an opaque zinc
 * surface (the alpha-fill glass idiom needs the gradient beneath — a floating
 * sheet has none), a drag handle on every sheet, an optional left-aligned title
 * and an optional [primaryAction] pinned full-width to the bottom. There is
 * deliberately no close button and no Cancel pill anywhere: swiping down (or
 * back) dismisses, on all three mobile clients.
 *
 * EXP-1021 retired the header ACTION slot: its one caller was the icon picker's
 * "No icon" reset, and a reset now rides the picker's own footer row
 * ([com.exponential.app.ui.components.picker.PickerActionRow]) so a sheet
 * carries one row idiom rather than a second one bolted to its title.
 *
 * The [content] slot is bounded — [SheetHeight.Fitted] caps the whole column at
 * [GlassSheetDefaults.FittedMaxHeightFraction] of the screen — but never
 * scrolled here: the caller owns its own scroller (a `LazyColumn`, a
 * `verticalScroll` Column, a grid), so nesting one inside another can't happen.
 *
 * material3's [ModalBottomSheet] already applies `imePadding` and the system-bar
 * insets, so call sites must not add `navigationBarsPadding()`/`imePadding()`.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GlassSheet(
    title: String?,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    height: SheetHeight = SheetHeight.Fitted,
    primaryAction: SheetPrimaryAction? = null,
    /** #EXP-2998: what the sheet edits, before its name (a device's icon). */
    titleIcon: ImageVector? = null,
    /** N-12: the Dock sheet wears the card's fill (ONE gray ×4). */
    containerColor: Color = GlassSheetDefaults.ContainerColor,
    content: @Composable ColumnScope.() -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val full = height == SheetHeight.Full
    val maxFittedHeight = (LocalConfiguration.current.screenHeightDp * GlassSheetDefaults.FittedMaxHeightFraction).dp
    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        // EXP-1043: back is OURS, not material3's. Its dismiss-on-back
        // registers an `OnBackInvokedCallback` straight on the sheet's dialog
        // WINDOW (API 33+), where it outranks every `BackHandler` inside the
        // sheet — a nested surface could then never take back for itself (the
        // sub-shell's open page returned to the card on the emulator only once
        // this moved). Handled in the content instead, on the dialog's
        // OnBackPressedDispatcher, where a nested handler wins the way it does
        // on any other screen. The cost is the system's predictive-back shrink
        // on the sheet itself; the dismissal is the same animation as before.
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = false),
        modifier = if (full) Modifier.statusBarsPadding() else Modifier,
        shape = RoundedCornerShape(topStart = GlassSheetDefaults.CornerRadius, topEnd = GlassSheetDefaults.CornerRadius),
        containerColor = containerColor,
        // EXP-1649: THE overlay scrim ×4 (web Sheet overlay `bg-black/60
        // backdrop-blur-sm`, the alert's): dimmed AND blurred, never M3's
        // light 32% wash.
        scrimColor = ScrimColor,
        dragHandle = { BottomSheetDefaults.DragHandle(color = GlassSheetDefaults.DragHandleColor) },
        // #EXP-2697: the bottom inset only. material3's default pads the top by
        // the status bar inset the sheet's OFFSET leaves unconsumed, so a sheet
        // nudged up past its anchor (a fling's bounce) grew taller, moved its
        // own anchor up and chased it under the status bar without ever
        // settling. A fitted sheet stops below the status bar anyway and a
        // full one pads it outside ([Modifier.statusBarsPadding] above).
        contentWindowInsets = { WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom) },
    ) {
        OverlayWindowBlur()
        // The sheet's own back, the same hide-then-dismiss the swipe takes.
        // Declared BEFORE the content so a handler the caller nests inside it
        // (the sub-shell's open page) is the more recent one and goes first.
        BackHandler {
            scope.launch { sheetState.hide() }.invokeOnCompletion {
                if (!sheetState.isVisible) onDismiss()
            }
        }
        Column(
            modifier = modifier
                // #EXP-2697: a fling the list leaves over never moves the sheet.
                .sheetListScroll()
                .fillMaxWidth()
                .then(if (full) Modifier.fillMaxHeight() else Modifier.heightIn(max = maxFittedHeight)),
        ) {
            if (title != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(
                            start = GlassSheetDefaults.HorizontalPadding,
                            end = GlassSheetDefaults.HorizontalPadding,
                            bottom = 12.dp,
                        ),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    titleIcon?.let { SettingsScopeIcon(it) }
                    Text(
                        title,
                        maxLines = if (titleIcon != null) 1 else Int.MAX_VALUE,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.titleMedium,
                        color = GlassSheetDefaults.TitleColor,
                        modifier = Modifier.weight(1f),
                    )
                }
            }
            // fill = false on a fitted sheet: the slot takes what the content
            // needs, up to whatever the 85 % cap leaves over.
            // N-6: the host rule — a picker inside this sheet opens INLINE in
            // the sheet's flow, never as a second sheet.
            // #EXP-2549: a sheet opened from a settings search result shows
            // ALL its rows (the page's filter mode stays on the page).
            CompositionLocalProvider(
                LocalPickerPresentation provides PickerPresentation.Inline,
                LocalSettingsFilter provides null,
                LocalSettingsRowCounter provides null,
            ) {
                Column(modifier = Modifier.weight(1f, fill = full)) {
                    content()
                }
            }
            // FEED-79: a failed action's toast draws above this sheet.
            OverlayToastHost()
            if (primaryAction != null) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.fillMaxWidth().padding(
                        start = GlassSheetDefaults.HorizontalPadding,
                        end = GlassSheetDefaults.HorizontalPadding,
                        top = 12.dp,
                        bottom = 16.dp,
                    ),
                ) {
                    if (primaryAction.note != null) {
                        Text(
                            primaryAction.note,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Secondary),
                            modifier = Modifier
                                .padding(end = 12.dp)
                                .then(primaryAction.noteTestTag?.let { Modifier.testTag(it) } ?: Modifier),
                        )
                    }
                    GlassSubmitButton(
                        label = primaryAction.label,
                        onClick = primaryAction.onClick,
                        enabled = primaryAction.enabled && !primaryAction.loading,
                        modifier = Modifier.weight(1f).then(primaryAction.testTag?.let { Modifier.testTag(it) } ?: Modifier),
                        // EXP-694: both take the button's own content color — an
                        // enabled submit is now a solid near-white fill, so a white
                        // glyph would vanish on it.
                        icon = when {
                            primaryAction.loading -> ({
                                InlineSpinner(
                                    size = 16.dp,
                                    strokeWidth = 2.dp,
                                    color = LocalContentColor.current,
                                )
                            })
                            primaryAction.icon != null -> ({
                                Icon(
                                    primaryAction.icon,
                                    contentDescription = null,
                                    modifier = Modifier.size(16.dp),
                                )
                            })
                            else -> null
                        },
                    )
                }
            } else {
                Spacer(Modifier.height(12.dp))
            }
        }
    }
}

// One sheet row: leading slot + label + trailing slot (a checkmark when
// [selected] and no explicit trailing). 44dp minimum touch height.
@Composable
fun GlassSheetRow(
    label: String,
    onClick: () -> Unit,
    selected: Boolean = false,
    enabled: Boolean = true,
    labelColor: Color = Ink.copy(alpha = if (enabled) 0.9f else TextEmphasis.Quaternary),
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = GlassSheetDefaults.HorizontalPadding, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (leading != null) {
            Box(modifier = Modifier.width(30.dp), contentAlignment = Alignment.CenterStart) {
                leading()
            }
        }
        Text(
            label,
            style = MaterialTheme.typography.bodyMedium,
            color = labelColor,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (trailing != null) {
            trailing()
        } else if (selected) {
            Icon(
                ExpIcons.uiCheck,
                contentDescription = "Selected",
                modifier = Modifier.size(18.dp),
                tint = Ink,
            )
        }
    }
}

// The inline search field the searchable sheets share — the exact styling the
// duplicate picker introduced (glass fill, no indicator line).
@Composable
fun GlassSheetSearchField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
) {
    GlassTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp),
        placeholder = placeholder,
        leadingIcon = {
            Icon(
                ExpIcons.navSearch,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
            )
        },
        singleLine = true,
    )
}
