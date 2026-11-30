package com.exponential.app.domain

/**
 * #FEED-328 (packages/domain-contract/fixtures/team-leave.json): what a left
 * team takes out of the local store, and where the phone lands. Replays the TS
 * reference `@exp/domain-contract/team-leave` (desktop `domain::team_leave`,
 * iOS ExpCore `TeamLeave.swift`).
 */
object TeamLeave {
    /** `landing.phone`: pop back to the root (Home, the team list). */
    const val LANDING = "home"

    /** `failure`: the failed-action toast's verb and thing. */
    const val FAILURE_VERB = "leave"
    const val FAILURE_THING = "the team"

    data class SyncedTable(val name: String, val columns: Collection<String>)
    data class Drop(val table: String, val column: String)

    /**
     * The `teams` row by `id`, and in every other synced table with a
     * `team_id` column, the team's rows by `team_id`. Input order kept; the
     * rest waits for the refetch.
     */
    fun drops(tables: List<SyncedTable>): List<Drop> = tables.mapNotNull { table ->
        when {
            table.name == "teams" -> Drop("teams", "id")
            "team_id" in table.columns -> Drop(table.name, "team_id")
            else -> null
        }
    }
}
