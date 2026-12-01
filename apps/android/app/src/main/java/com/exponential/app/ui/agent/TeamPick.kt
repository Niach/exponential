package com.exponential.app.ui.agent

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.TeamsPick
import com.exponential.app.ui.components.GlassPill
import com.exponential.app.ui.components.PillSize
import com.exponential.app.ui.components.TeamAvatar
import com.exponential.app.ui.scope.ScopePickerSheet
import com.exponential.app.ui.scope.ScopePill

// #EXP-1715 (composer-menu.json `teamsPick`, web `team-pick.tsx`): the
// viewer's Assistant's Teams pick, which teams a turn may touch. #EXP-2249
// (`scopePill`): made in the composer's scope pill (THE ScopePicker, mode
// `team`), never in the "+"; nothing picked = every team (null). While the pick is a
// subset, the picked teams ride as the composer's removable pill chips.

/** One team the pick offers (the synced `teams` row's mark + name). */
data class PickTeam(val id: String, val name: String, val iconUrl: String?)

/** The pick of a composer talking to the viewer's Assistant; null elsewhere. */
data class TeamsPickBinding(
    val teams: List<PickTeam>,
    /** null = every team. */
    val picked: List<String>?,
    val onChange: (List<String>?) -> Unit,
    val owner: TeamsPick.Owner = TeamsPick.Owner.Assistant,
    /** #EXP-2249: the surface's recents and the default it opened on (Home). */
    val recents: List<ScopePicker.Entry> = emptyList(),
    val resolved: ScopePicker.Default? = null,
    /** Counts the cues that moved it (#EXP-2275). */
    val flash: Int = 0,
) {
    val ids: List<String> get() = teams.map { it.id }

    /** #EXP-2249: Home's plain chat picks ONE team; every other pick checks teams. */
    val single: Boolean get() = owner == TeamsPick.Owner.Home

    private val source: ScopeSource get() = ScopeSource(
        world = ScopePicker.World(teams.map { ScopePicker.Team(it.id, it.name) }, emptyList()),
        teamIcons = teams.associate { it.id to it.iconUrl },
    )

    fun label(): String = ScopePicker.pillLabel(
        source.world,
        ScopePicker.Mode.TEAM,
        ScopePicker.Value(teamId = picked?.firstOrNull(), teamIds = picked),
        multi = !single,
    )

    @Composable
    internal fun Sheet(onDismiss: () -> Unit) = ScopePickerSheet(
        source = source,
        mode = ScopePicker.Mode.TEAM,
        value = ScopePicker.Value(teamId = picked?.firstOrNull(), teamIds = picked),
        onPick = { onChange(listOf(it.team)) },
        onDismiss = onDismiss,
        recents = recents,
        resolved = resolved,
        checked = TeamsPick.pickedIds(picked, ids),
        onToggle = if (single) null else { next -> onChange(TeamsPick.next(next, ids)) },
    )
}

/** #EXP-2249 (composer-menu.json `scopePill`): the composer's scope pill,
 *  right of the "+"; only a viewer with more than one team sees one. */
@Composable
internal fun ComposerScopePill(
    binding: TeamsPickBinding?,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onOpenChange: (Boolean) -> Unit = {},
) {
    if (binding == null || binding.teams.size < 2) return
    var open by remember { mutableStateOf(false) }
    fun set(next: Boolean) {
        open = next
        onOpenChange(next)
    }
    ScopePill(binding.label(), onClick = { set(true) }, enabled = enabled, modifier = modifier, flash = binding.flash)
    if (open) binding.Sheet(onDismiss = { set(false) })
}

/** A team chip's tag (`agent-composer-chip-team-{id}`, web's). */
fun teamChipTestId(teamId: String): String = "agent-composer-chip-team-$teamId"

/** The picked teams as the composer's chips (a subset only): the team's
 *  mark + name + the remove ✕ (THE removable subject chip). */
@Composable
internal fun TeamPickChips(binding: TeamsPickBinding, enabled: Boolean, modifier: Modifier = Modifier) {
    val chosen = TeamsPick.chips(binding.picked, binding.teams) { it.id }
    // #EXP-2249: the pill already names a pick of one team.
    if (chosen.size < 2) return
    val removable = TeamsPick.removable(binding.owner, chosen.map { it.id })
    FlowRow(
        modifier = modifier.fillMaxWidth().padding(bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        chosen.forEach { team ->
            GlassPill(
                team.name,
                size = PillSize.Sm,
                leading = { TeamAvatar(team.iconUrl, size = 12.dp) },
                trailing = if (team.id !in removable) null else {
                    {
                        ChipClose(
                            contentDescription = "Remove ${team.name}",
                            testTag = "agent-composer-chip-team-${team.id}-remove",
                            onClick = { if (enabled) binding.onChange(TeamsPick.remove(binding.picked, binding.ids, team.id)) },
                        )
                    }
                },
                shrinkLabel = true,
                modifier = Modifier
                    .align(Alignment.CenterVertically)
                    .widthIn(max = 256.dp)
                    .testTag(teamChipTestId(team.id)),
            )
        }
    }
}

/** The synced teams as the pick's rows (the switcher's order). */
internal fun pickTeams(rows: List<com.exponential.app.data.db.TeamEntity>): List<PickTeam> =
    rows.map { PickTeam(it.id, it.name, it.iconUrl) }
