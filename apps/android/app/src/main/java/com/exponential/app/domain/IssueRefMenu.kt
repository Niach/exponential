package com.exponential.app.domain

/**
 * #EXP-2278 (fixtures/issue-ref-menu.json, whose `$comment` is the spec): THE
 * `#` issue reference menu over EVERY member team. The caller ranks the whole
 * pool with THE [IssueSearch] engine (no limit); [arrange] orders the ranked
 * rows (exact identifier hits, then the home team, then the other teams),
 * drops teams the viewer is not in, cuts at `limit` and badges every row that
 * is not the home team's with its team's name. Mirrors the TS reference
 * `arrangeIssueRefMenu` (src/issue-ref-menu.ts), iOS `IssueRefMenu.swift`,
 * desktop `domain::issue_ref_menu`.
 */
object IssueRefMenu {

    interface Row {
        val id: String
        val identifier: String

        /** The row's team; null = unknown (dropped). */
        val teamId: String?
    }

    data class Team(val id: String, val name: String)

    /** [badge] = the row's team name when it is not the home team's; null otherwise. */
    data class Entry<T : Row>(val row: T, val badge: String?)

    /**
     * The query's tokens as the engine normalizes them (issue-search.json):
     * trimmed, one leading `#` dropped, lowercased, whitespace-split, each
     * token shorn of one leading `#`, empties dropped.
     */
    fun tokens(query: String): List<String> {
        var q = query.trim()
        if (q.startsWith("#")) q = q.substring(1).trim()
        return q.lowercase()
            .split(Regex("\\s+"))
            .map { if (it.startsWith("#")) it.substring(1) else it }
            .filter { it.isNotEmpty() }
    }

    fun <T : Row> arrange(
        ranked: List<T>,
        query: String,
        /** The home team; null = none (every row badged). */
        teamId: String?,
        /** The viewer's teams (a row of any other team is dropped). */
        teams: List<Team>,
        limit: Int,
    ): List<Entry<T>> {
        val names = teams.associate { it.id to it.name }
        val tokens = tokens(query).toSet()
        val exact = ArrayList<T>()
        val own = ArrayList<T>()
        val others = ArrayList<T>()
        for (row in ranked) {
            val team = row.teamId ?: continue
            if (team !in names) continue
            when {
                row.identifier.lowercase() in tokens -> exact.add(row)
                teamId != null && team == teamId -> own.add(row)
                else -> others.add(row)
            }
        }
        return (exact + own + others).take(maxOf(0, limit)).map { row ->
            Entry(row, if (teamId != null && row.teamId == teamId) null else names[row.teamId])
        }
    }
}
