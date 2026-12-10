package com.exponential.app.ui.agent

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.exponential.app.data.scope.ScopeSource
import com.exponential.app.domain.ScopePicker
import com.exponential.app.domain.TeamsPick
import com.exponential.app.ui.scope.ScopeSelect
import com.exponential.app.ui.scope.scopeReason

// #EXP-1715 (composer-menu.json `teamsPick`, web `team-pick.tsx`): the
// viewer's Assistant's Teams pick, which teams a turn may touch. #EXP-2249
// (`scopePill`): made in the composer's scope pill (THE ScopePicker, mode
// `team`), never in the "+"; nothing picked = every team (null). #EXP-2321:
// the pill is the ONE place the pick shows (no chip row); its multi sheet
// stays open while toggling (scope-picker.json `multiPick`). #EXP-2625: the
// pill and its sheet ARE the genUI Select (`ScopeSelect`).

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
    /** #EXP-2668 (composer-context-row.json `team-read`): a team agent's own
     *  team, shown and never changed. */
    val readOnly: Boolean = false,
) {
    val ids: List<String> get() = teams.map { it.id }

    /** #EXP-2249: Home's plain chat picks ONE team; every other pick checks teams. */
    val single: Boolean get() = owner == TeamsPick.Owner.Home

    internal val source: ScopeSource get() = ScopeSource(
        world = ScopePicker.World(teams.map { ScopePicker.Team(it.id, it.name) }, emptyList()),
        teamIcons = teams.associate { it.id to it.iconUrl },
    )

    /** #EXP-2321: a plain root's own team never unchecks. */
    internal val locked: String? get() = (owner as? TeamsPick.Owner.Root)?.own

    /** #EXP-2321: the pill's accessibility label, the checked teams' names. */
    fun description(): String? = if (single) null else ScopePicker.multiNames(source.world.teams, picked).joinToString(", ")

    /** The pick as the scope value (single = its one team). */
    internal val value: ScopePicker.Value get() = ScopePicker.Value(teamId = picked?.firstOrNull(), teamIds = picked)

    /** A Select change: single = its team; multi = the checked set (null = every team). */
    internal fun apply(next: ScopePicker.Value) {
        if (single) next.teamId?.let { onChange(listOf(it)) } else onChange(next.teamIds)
    }
}

/** #EXP-2249 (composer-menu.json `scopePill`): the composer's scope pill;
 *  only a viewer with more than one team sees one. #EXP-2668: it lives in
 *  the context row under the card ([subtle]); a read-only binding (an
 *  agent's team) always shows. */
@Composable
internal fun ComposerScopePill(
    binding: TeamsPickBinding?,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onOpenChange: (Boolean) -> Unit = {},
    subtle: Boolean = false,
) {
    if (binding == null || (binding.teams.size < 2 && !binding.readOnly)) return
    ScopeSelect(
        source = binding.source,
        mode = ScopePicker.Mode.TEAM,
        value = binding.value,
        onChange = binding::apply,
        modifier = modifier,
        multi = !binding.single,
        locked = binding.locked,
        current = binding.locked ?: binding.current,
        enabled = enabled,
        flash = binding.flash,
        reason = if (binding.single) scopeReason(binding.resolved, binding.value) else null,
        description = binding.description(),
        onOpenChange = onOpenChange,
        subtle = subtle,
        readOnly = binding.readOnly,
    )
}

/** The synced teams as the pick's rows (the switcher's order). */
internal fun pickTeams(rows: List<com.exponential.app.data.db.TeamEntity>): List<PickTeam> =
    rows.map { PickTeam(it.id, it.name, it.iconUrl) }
