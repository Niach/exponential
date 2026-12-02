package com.exponential.app.ui.agent

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.TeamsPick
import com.exponential.app.ui.scope.ScopePickerSheet
import com.exponential.app.ui.scope.ScopePill

// #EXP-1715 (composer-menu.json `teamsPick`, web `team-pick.tsx`): the
// viewer's Assistant's Teams pick, which teams a turn may touch. #EXP-2249
// (`scopePill`): made in the composer's scope pill (THE ScopePicker, mode
// `team`), never in the "+"; nothing picked = every team (null). #EXP-2321:
// the pill is the ONE place the pick shows (no chip row); its multi sheet
// stays open while toggling (scope-picker.json `multiPick`).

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
    /** #EXP-2321: the `Only this team` shortcut's team (the Assistant's =
     *  the screen's team); a plain root's is its own. null = disabled. */
    val current: String? = null,
) {
    val ids: List<String> get() = teams.map { it.id }

    /** #EXP-2249: Home's plain chat picks ONE team; every other pick checks teams. */
    val single: Boolean get() = owner == TeamsPick.Owner.Home

    private val source: ScopeSource get() = ScopeSource(
        world = ScopePicker.World(teams.map { ScopePicker.Team(it.id, it.name) }, emptyList()),
        teamIcons = teams.associate { it.id to it.iconUrl },
    )

    /** #EXP-2321: a plain root's own team never unchecks. */
    private val locked: String? get() = (owner as? TeamsPick.Owner.Root)?.own

    /** #EXP-2321: the pill's accessibility label, the checked teams' names. */
    fun description(): String? = if (single) null else ScopePicker.multiNames(source.world.teams, picked).joinToString(", ")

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
        checked = picked,
        onToggle = if (single) null else onChange,
        locked = locked,
        current = locked ?: current,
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
    ScopePill(
        binding.label(),
        onClick = { set(true) },
        enabled = enabled,
        modifier = modifier,
        flash = binding.flash,
        description = binding.description(),
    )
    if (open) binding.Sheet(onDismiss = { set(false) })
}

/** The synced teams as the pick's rows (the switcher's order). */
internal fun pickTeams(rows: List<com.exponential.app.data.db.TeamEntity>): List<PickTeam> =
    rows.map { PickTeam(it.id, it.name, it.iconUrl) }
