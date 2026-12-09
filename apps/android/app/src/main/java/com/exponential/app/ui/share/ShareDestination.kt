package com.exponential.app.ui.share

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.ShareTargets
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.GlassPillDefaults
import com.exponential.app.ui.components.PillMode
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.SectionHeader
import com.exponential.app.ui.theme.glassGroup
import com.exponential.app.ui.icons.ExpIcons
import com.exponential.app.ui.scope.ScopeSelect
import com.exponential.app.ui.scope.ScopeValueLead
import com.exponential.app.ui.settings.SettingsRow
import com.exponential.app.ui.theme.TextEmphasis

/**
 * #EXP-2249 (share-targets.json `issuePage`): where a shared issue goes. The
 * "Create in" group (Team, Board: each opens THE ScopePicker, #EXP-2625 the
 * genUI Select's sheet) over the recent destinations as one-tap chips.
 */
@Composable
internal fun ShareDestination(
    source: ScopeSource,
    value: ScopePicker.Value,
    recents: List<ScopePicker.Entry>,
    resolved: ScopePicker.Default?,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val onOpen = { open = true }
    val team = source.world.teams.firstOrNull { it.id == value.teamId }
    val board = value.boardId?.let { source.boards[it] }
    Column(Modifier.fillMaxWidth().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionHeader(ShareTargets.CREATE_IN)
        Column(Modifier.fillMaxWidth().glassGroup().padding(vertical = 4.dp)) {
            SettingsRow(
                icon = ExpIcons.uiTeam,
                title = ShareTargets.ISSUE_TEAM,
                leading = { ScopeValueLead(source, value.teamId, null, 22.dp) },
                trailing = { RowValue(team?.name ?: ScopePicker.COPY_CHOOSE_TEAM, set = team != null) },
                onClick = onOpen,
                modifier = Modifier.testTag("share-issue-team"),
            )
            SettingsRow(
                icon = ExpIcons.navBoards,
                title = ShareTargets.ISSUE_BOARD,
                leading = board?.let { { ScopeValueLead(source, value.teamId, it.id, 20.dp) } },
                trailing = { RowValue(board?.name ?: ScopePicker.COPY_CHOOSE_BOARD, set = board != null) },
                onClick = onOpen,
                modifier = Modifier.testTag("share-issue-board"),
            )
        }
        ScopeSelect(
            source = source,
            mode = ScopePicker.Mode.TEAM_BOARD,
            value = value,
            onChange = { next -> next.boardId?.let(onPick) },
            title = ScopePicker.SELECT_COPY_CREATE_TITLE,
            open = open,
            hidden = true,
            onOpenChange = { if (!it) open = false },
        )
        val chips = remember(source, recents, resolved) {
            ScopePicker.options(source.world, ScopePicker.Mode.TEAM_BOARD, recents = recents, resolved = resolved)
                .firstOrNull { it.id == "suggested" }?.options.orEmpty().take(ShareTargets.RECENT_CHIPS)
        }
        if (chips.isNotEmpty()) {
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                chips.forEach { chip ->
                    GlassPill(
                        ScopePicker.pillLabel(source.world, ScopePicker.Mode.TEAM_BOARD, ScopePicker.Value(chip.team, chip.board)),
                        mode = PillMode.Select,
                        selected = chip.board == value.boardId,
                        size = PillSize.Md,
                        leading = { ScopeValueLead(source, chip.team, chip.board, GlassPillDefaults.SmGlyphSize) },
                        onClick = { chip.board?.let(onPick) },
                        shrinkLabel = true,
                        modifier = Modifier.widthIn(max = 280.dp).testTag("share-issue-recent-${chip.id}"),
                    )
                }
            }
        }
    }
}

/** A row's value: the name muted, an unset one quieter. */
@Composable
private fun RowValue(text: String, set: Boolean) {
    Text(
        text,
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (set) TextEmphasis.Secondary else TextEmphasis.Tertiary),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.widthIn(max = 200.dp).padding(end = 8.dp),
    )
}
