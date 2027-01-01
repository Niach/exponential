package com.exponential.app.navigation

import androidx.compose.runtime.staticCompositionLocalOf

/**
 * EXP-920: where an entity-preview sheet's "Open" lands — one target per
 * detail surface a synced row can have on the phone. The transcript's chips
 * name any of the contract's kinds, so the screen gets ONE navigator
 * rather than a lambda per kind.
 */
sealed interface EntityTarget {
    /** EXP-1241: [commentId] = open the issue scrolled to that comment. */
    data class Issue(val id: String, val commentId: String? = null) : EntityTarget
    data class Board(val id: String) : EntityTarget
    data class Session(val id: String) : EntityTarget
    /** NEW-7: a prompt's Settings page (prompts replaced actions). */
    data class Prompt(val id: String) : EntityTarget
    /** NEW-7: Settings → Prompts. */
    data class Prompts(val teamId: String?) : EntityTarget
    /** NEW-7: an agent's conversation (the caller's DM with it). */
    data class Agent(val id: String) : EntityTarget
    data object Devices : EntityTarget
    /** #EXP-1381: the team settings category's own page (a `SettingsNav` id)
     *  of the team the surface shows (null = the Teams page). */
    data class TeamSettings(val teamId: String?, val section: String) : EntityTarget
    /** The team's page (a status or team ref): every member sees it, unlike
     *  the owner-only General page. */
    data class Team(val teamId: String?) : EntityTarget
    data object Inbox : EntityTarget
    /** #EXP-2973 (getting-started.json `new-issue`): THE New composer on its Issue tab. */
    data class NewIssue(val boardId: String?) : EntityTarget
    /** #EXP-2175 (getting-started.json `new-repository`): New › Repository. */
    data class NewRepository(val teamId: String) : EntityTarget
    /** #EXP-2175 (getting-started.json `ci`): THE CI page. */
    data object Ci : EntityTarget
    /** #EXP-2372 (cloud-device.json `firstPrompt`): THE composer with the
     *  team, the repository and the machine ([deviceId]) picked. */
    data class NewChat(val teamId: String, val repositoryId: String, val deviceId: String) : EntityTarget
}

fun interface EntityNavigator {
    fun open(target: EntityTarget)
}

/**
 * Provided ONCE around the nav host with the controller; the default is a
 * no-op so a preview or a test composition still renders the chips, just
 * without anywhere to go.
 */
val LocalEntityNavigator = staticCompositionLocalOf<EntityNavigator> { EntityNavigator { } }
