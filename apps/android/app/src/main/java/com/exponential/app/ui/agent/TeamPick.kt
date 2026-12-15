package com.exponential.app.ui.agent

// #EXP-2782 (composer-menu.json `teamsPick`, scope-picker.json): no composer
// draws a multi Teams pick any more (the Assistant has no team scope; a new
// plain chat's teams are the New composer's team filter). What stays: a
// team as the pickers' rows see it.

/** One team a picker offers (the synced `teams` row's mark + name). */
data class PickTeam(val id: String, val name: String, val iconUrl: String?)

/** The synced teams as picker rows (the sidebar's order). */
internal fun pickTeams(rows: List<com.exponential.app.data.db.TeamEntity>): List<PickTeam> =
    rows.map { PickTeam(it.id, it.name, it.iconUrl) }
