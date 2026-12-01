package com.exponential.app.ui.markdown

import com.exponential.app.domain.IssueRefMenu
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2278 (issue-ref-menu.json): the `#` sheet's rows span every member
 * team, the home team first, another team's row badged with its name; pills
 * resolve another team's identifier, the home team first on a shared one.
 */
class IssueRefMenuHandlerTest {

    private fun target(id: String, identifier: String, team: String, createdAt: String) =
        IssueRefTarget(issueId = id, identifier = identifier, title = "Title $identifier", createdAt = createdAt, teamId = team)

    private val exp1 = target("exp1", "EXP-1", "t-exp", "2026-11-01T00:00:00Z")
    private val er1 = target("er1", "ER-1", "t-er", "2026-11-03T00:00:00Z")
    private val er2 = target("er2", "ER-2", "t-er", "2026-11-02T00:00:00Z")
    private val pool = IssueRefMenuPool(
        targets = listOf(er1, er2, exp1),
        teams = listOf(IssueRefMenu.Team("t-er", "Eregion"), IssueRefMenu.Team("t-exp", "Exponential")),
        homeTeamId = "t-exp",
    )
    private val handler = IssueRefHandler(listOf(exp1), menu = pool) { }

    @Test
    fun `empty query lists the home team first then the others badged`() {
        assertEquals(
            listOf("exp1" to null, "er1" to "Eregion", "er2" to "Eregion"),
            handler.menuSearch("", emptyList()).map { it.row.issueId to it.badge },
        )
    }

    @Test
    fun `another team's exact identifier tops the list`() {
        assertEquals("er2", handler.menuSearch("ER-2", emptyList()).first().row.issueId)
    }

    @Test
    fun `server hits of another team are badged through their team`() {
        val hit = IssueRefTarget(issueId = "er9", identifier = "ER-9", title = "Comment match", teamId = "t-er")
        val rows = handler.menuSearch("comment", listOf(hit))
        assertEquals(listOf("er9" to "Eregion"), rows.map { it.row.issueId to it.badge })
    }

    @Test
    fun `pills resolve another team's identifier, home team first on a shared one`() {
        assertEquals("er1", handler.resolve("er-1")?.issueId)
        val clash = target("er-exp1", "EXP-1", "t-er", "2026-11-05T00:00:00Z")
        val shared = IssueRefHandler(emptyList(), menu = pool.copy(targets = listOf(clash, exp1))) { }
        assertEquals("exp1", shared.resolve("EXP-1")?.issueId)
    }

    @Test
    fun `without a menu the sheet is the surface's own pool, unbadged`() {
        val plain = IssueRefHandler(listOf(exp1)) { }
        assertEquals(listOf("exp1" to null), plain.menuSearch("", emptyList()).map { it.row.issueId to it.badge })
    }
}
