package com.exponential.app.ui.scope

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.ui.components.BoardIcon
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.TeamAvatar
import com.exponential.app.ui.components.picker.Picker
import com.exponential.app.ui.components.picker.PickerDefaults
import com.exponential.app.ui.components.picker.PickerItem
import com.exponential.app.ui.components.picker.PickerItemBody
import com.exponential.app.ui.components.picker.PickerMode
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.theme.DesignTokens
import com.exponential.app.ui.theme.Motion
import com.exponential.app.ui.theme.TextEmphasis
import kotlinx.coroutines.delay

// #EXP-2249 (scope-picker.json): THE ScopePicker, one pill + one sheet for
// every place a team, or a team › board, is chosen. The model is the pure
// `domain/ScopePicker`; the sheet is THE Picker.

/** The pill: the value, always; opens the sheet. [flash] counts the cues that
 *  moved the value: each paints it in the accent for a moment. */
@Composable
fun ScopePill(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leading: (@Composable () -> Unit)? = null,
    flash: Int = 0,
) {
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
    GlassPill(
        label,
        size = PillSize.Sm,
        mode = PillMode.Action,
        enabled = enabled,
        onClick = onClick,
        leading = leading,
        trailing = {
            Icon(
                ExpIcons.uiChevronDown,
                contentDescription = null,
                modifier = Modifier.size(12.dp),
                tint = lerp(Color.White.copy(alpha = TextEmphasis.Tertiary), DesignTokens.Palette.PrimaryForeground, accent),
            )
        },
        shrinkLabel = true,
        flash = accent,
        modifier = modifier.testTag(ScopePicker.TEST_ID_PILL),
    )
}

/** A row's lead: the board's glyph in its colour, else THE team avatar. */
@Composable
private fun ScopeLead(source: ScopeSource, teamId: String, boardId: String?) {
    val board = boardId?.let { source.boards[it] }
    Box(Modifier.size(PickerDefaults.IconSize)) {
        if (board != null) {
            BoardIcon(board, size = PickerDefaults.IconSize)
        } else {
            TeamAvatar(source.teamIcons[teamId], size = PickerDefaults.IconSize)
        }
    }
}

@Composable
private fun RowScope.ScopeRowBody(source: ScopeSource, item: PickerItem<String>, option: ScopePicker.Option) {
    ScopeLead(source, option.team, option.board)
    Spacer(Modifier.width(PickerDefaults.LeadingGap))
    androidx.compose.foundation.layout.Row(
        modifier = Modifier.weight(1f).testTag(ScopePicker.optionTestId(option.id)),
        verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
    ) {
        PickerItemBody(item)
        option.prefix?.let { prefix ->
            Spacer(Modifier.width(PickerDefaults.LeadingGap))
            Text(
                prefix,
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                maxLines = 1,
            )
        }
    }
}

/**
 * The sheet: search, Suggested, then the sections. Single picks report the
 * option; multi ([onToggle] set) the whole checked set of team ids.
 */
@Composable
fun ScopePickerSheet(
    source: ScopeSource,
    mode: ScopePicker.Mode,
    value: ScopePicker.Value,
    onPick: (ScopePicker.Option) -> Unit,
    onDismiss: () -> Unit,
    recents: List<ScopePicker.Entry> = emptyList(),
    /** The default this draft opened on: it leads Suggested and, while it is
     *  still the value, says why under the rows ([ScopePicker.REASON_HINTS]). */
    resolved: ScopePicker.Default? = null,
    checked: List<String>? = null,
    onToggle: ((Set<String>) -> Unit)? = null,
    /** The sheet's headline (a move must not read as a plain board switch). */
    title: String = if (mode == ScopePicker.Mode.TEAM_BOARD) "Board" else "Team",
) {
    val multi = onToggle != null
    var query by remember { mutableStateOf("") }
    val sections = remember(source, mode, multi, recents, resolved, query) {
        ScopePicker.options(source.world, mode, multi, recents, resolved, query)
    }
    // A Suggested row repeats a section's: the key says which one it is.
    val options = remember(sections) {
        sections.flatMap { section -> section.options.map { "${section.id}/${it.id}" to it } }.toMap()
    }
    val items = remember(sections) {
        sections.flatMap { section ->
            section.options.map { option ->
                PickerItem("${section.id}/${option.id}", option.label, description = option.hint, section = section.title)
            }
        }
    }
    val current = if (mode == ScopePicker.Mode.TEAM_BOARD) value.boardId else value.teamId
    val picked = options.filterValues { if (multi) it.team in checked.orEmpty() else it.id == current }.keys
    val hint = resolved?.reason
        ?.takeIf { !multi && resolved.teamId == value.teamId && resolved.boardId == value.boardId }
        ?.let { ScopePicker.REASON_HINTS[it] }
    Picker(
        items = items,
        mode = if (multi) PickerMode.Multi else PickerMode.Single,
        checkMarks = true,
        value = picked,
        onChange = { next ->
            if (onToggle != null) {
                val hidden = checked.orEmpty().filter { id -> options.values.none { it.team == id } }
                // The last checked team stays: a turn always touches one.
                val teams = (hidden + next.mapNotNull { options[it]?.team }).toSet()
                if (teams.isNotEmpty()) onToggle(teams)
            } else {
                next.firstOrNull()?.let { options[it] }?.let(onPick)
            }
        },
        search = true,
        query = query,
        onQueryChange = { query = it },
        filter = false,
        title = title,
        emptyText = if (mode == ScopePicker.Mode.TEAM_BOARD) "No boards" else "No teams",
        open = true,
        onOpenChange = { open -> if (!open) onDismiss() },
        caption = hint?.let { text ->
            {
                Text(
                    text,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface.copy(alpha = TextEmphasis.Tertiary),
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp),
                )
            }
        },
        renderItem = { item -> options[item.value]?.let { ScopeRowBody(source, item, it) } },
    )
}

/** A value's lead for a pill or row: the board's glyph, else the team's mark. */
@Composable
fun ScopeValueLead(source: ScopeSource, teamId: String?, boardId: String?, size: androidx.compose.ui.unit.Dp) {
    val board = boardId?.let { source.boards[it] }
    when {
        board != null -> BoardIcon(board, size = size)
        else -> TeamAvatar(teamId?.let { source.teamIcons[it] }, size = size)
    }
}
