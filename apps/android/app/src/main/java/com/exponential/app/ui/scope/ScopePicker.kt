package com.exponential.app.ui.scope

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.components.GenUiSelect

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
    /** #EXP-2668: the composer context row's quiet trigger (`triggerVariant: subtle`). */
    subtle: Boolean = false,
    /** #EXP-2668: the value shown, never changed (select-picker.json (13)). */
    readOnly: Boolean = false,
) {
    val props = remember(source, mode, value, multi, current, reason, title, subtle, readOnly) {
        val base = ScopePicker.selectProps(source.world, mode, value, multi, current, source.teamIcons, reason, title)
        if (!subtle && !readOnly) {
            base
        } else {
            kotlinx.serialization.json.JsonObject(
                base + listOfNotNull(
                    if (subtle) "triggerVariant" to kotlinx.serialization.json.JsonPrimitive("subtle") else null,
                    if (readOnly) "readOnly" to kotlinx.serialization.json.JsonPrimitive(true) else null,
                ),
            )
        }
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
