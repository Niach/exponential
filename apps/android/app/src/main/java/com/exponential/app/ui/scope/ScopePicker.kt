package com.exponential.app.ui.scope

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.components.BoardIcon
import com.exponential.app.ui.components.GenUiSelect
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassPillDefaults
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.Motion
import kotlinx.coroutines.delay

// #EXP-2249 (scope-picker.json): THE ScopePicker, one control for every place
// a team, or a team › board, is chosen. #EXP-2625 (`select`): it IS the genUI
// Select ×4: ONE surface holding the node `ScopePicker.selectProps` builds
// (its button trigger, the phone bottom sheet with presets, avatars, search
// past 8 and Done painted by the core); its `change {value}` maps through
// `ScopePicker.selectChange`. The model (recents, default resolution) stays
// the pure `domain/ScopePicker`.

/**
 * The scope pick. [flash] counts the cues that moved the value: each rings
 * the trigger in the accent for a moment; [reason] (the resolved default's,
 * while it is still the value) puts its hint ([ScopePicker.REASON_HINTS]) on
 * the picked option as its muted description, in the popover and the sheet
 * alike (scope-picker.json `select` REASON). Multi
 * ([multi], #EXP-2321) = the Assistant's teams: [locked] never unchecks,
 * [current] is the `Only <team>` preset's team. [title] = the phone sheet's
 * title (#EXP-2628: [ScopePicker.SELECT_COPY_MOVE_TITLE] /
 * [ScopePicker.SELECT_COPY_CREATE_TITLE]). [open] opens it from the
 * host (a row, a menu entry); [hidden] = no trigger of its own (the sheet
 * alone, a menu's Move). [onOpenChange] reports the sheet opening / closing.
 * The host is THE shared [GenUiSelect].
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
    reason: String? = null,
    description: String? = null,
    title: String? = null,
    open: Boolean = false,
    hidden: Boolean = false,
    onOpenChange: (Boolean) -> Unit = {},
) {
    val props = remember(source, mode, value, multi, current, reason, title) {
        ScopePicker.selectProps(source.world, mode, value, multi, current, source.teamIcons, reason, title)
    }
    val latest = rememberUpdatedState(onChange)
    val select = @Composable { m: Modifier ->
        GenUiSelect(
            surfaceId = "scope-select",
            props = props,
            onChange = { raw -> latest.value(ScopePicker.selectChange(source.world, mode, raw, multi, locked)) },
            modifier = m,
            enabled = enabled,
            open = open,
            hidden = hidden,
            onOpenChange = onOpenChange,
            flash = flash,
            flashMs = ScopePicker.FLASH_MS,
            description = description,
            node = "scope",
        )
    }
    if (hidden) {
        select(modifier)
        return
    }
    Row(
        modifier = modifier.testTag(ScopePicker.TEST_ID_PILL),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        select(Modifier)
    }
}

/**
 * #EXP-2668 (scope-picker.json `chip`): New issue's board chip, the FIRST
 * property chip. It reads like its siblings (a Sm [GlassPill]: the board's
 * glyph in its colour, else THE board fallback, then
 * [ScopePicker.chipLabel]) and hosts THE Select above, hidden, with the chip
 * as its trigger (the issue detail's Move to board way); [flash] rings the
 * chip, [reason] stays the picked row's description. Always enabled: an
 * unboarded draft always offers its pick.
 */
@Composable
fun ScopeBoardChip(
    source: ScopeSource,
    value: ScopePicker.Value,
    onChange: (ScopePicker.Value) -> Unit,
    modifier: Modifier = Modifier,
    flash: Int = 0,
    reason: String? = null,
    title: String? = null,
) {
    var open by remember { mutableStateOf(false) }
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
    val accent by animateFloatAsState(if (flashing) 1f else 0f, Motion.slow(), label = "scope-chip-flash")
    val board = value.boardId?.let { source.boards[it] }
    Box(modifier) {
        GlassPill(
            ScopePicker.chipLabel(source.world, value),
            size = PillSize.Sm,
            onClick = { open = true },
            leading = board?.let { b -> { BoardIcon(b, size = GlassPillDefaults.SmGlyphSize) } },
            icon = if (board == null) ExpIcons.navBoards else null,
            maxLines = 1,
            modifier = Modifier
                .border(1.dp, DesignTokens.Palette.PrimaryForeground.copy(alpha = accent), CircleShape)
                .testTag(ScopePicker.TEST_ID_CHIP),
        )
        if (open) {
            ScopeSelect(
                source = source,
                mode = ScopePicker.Mode.TEAM_BOARD,
                value = value,
                onChange = onChange,
                reason = reason,
                title = title,
                open = true,
                hidden = true,
                onOpenChange = { if (!it) open = false },
            )
        }
    }
}

/** The resolved default's reason while it is still the value (single picks). */
fun scopeReason(resolved: ScopePicker.Default?, value: ScopePicker.Value): String? =
    resolved?.reason?.takeIf { resolved.teamId == value.teamId && resolved.boardId == value.boardId }

/** A value's lead for a pill or row: the board's glyph, else the team's mark. */
@Composable
fun ScopeValueLead(source: ScopeSource, teamId: String?, boardId: String?, size: androidx.compose.ui.unit.Dp) {
    val board = boardId?.let { source.boards[it] }
    when {
        board != null -> com.exponential.app.ui.components.BoardIcon(board, size = size)
        else -> com.exponential.app.ui.components.TeamAvatar(teamId?.let { source.teamIcons[it] }, size = size)
    }
}
