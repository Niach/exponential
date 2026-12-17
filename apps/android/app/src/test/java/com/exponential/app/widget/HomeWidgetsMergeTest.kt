package com.exponential.app.widget

import com.exponential.app.domain.HomeWidgets
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #EXP-2782: the home widgets read every signed-in server, merged. */
class HomeWidgetsMergeTest {
    private fun issue(id: String, assignee: String?) = HomeWidgets.Issue(
        id, "E-$id", "Issue $id", "s-$id", "b", "t", "high", 0.0, assignee, "2026-12-15T10:00:00Z",
    )

    private fun card(id: String) = HomeWidgets.NeedsYouInput(id, "s-$id", "r-$id", "question", "chat", "Card $id", "1h")

    private fun part(
        me: String?,
        issues: List<HomeWidgets.Issue> = emptyList(),
        cards: List<Pair<HomeWidgets.NeedsYouInput, String>> = emptyList(),
        statuses: Map<String, WidgetStatusLook> = emptyMap(),
        locked: Set<String> = emptySet(),
    ) = WidgetData(me, emptyList(), emptyList(), statuses, issues, cards.map { it.first }, locked, cards.map { it.second })

    @Test
    fun `no signed-in server is the signed-out widget`() {
        assertNull(mergeWidgetData(emptyList()).me)
        assertNull(mergeWidgetData(listOf(part(null, issues = listOf(issue("1", "u"))))).me)
        assertEquals(emptyList<HomeWidgets.Issue>(), mergeWidgetData(listOf(part(null, issues = listOf(issue("1", "u"))))).issues)
    }

    @Test
    fun `one server passes through unchanged`() {
        val only = part("me-a", issues = listOf(issue("1", "me-a")))
        assertEquals(only, mergeWidgetData(listOf(only, part(null))))
    }

    @Test
    fun `each server's own assignee counts as the viewer's`() {
        val merged = mergeWidgetData(
            listOf(
                part("me-a", issues = listOf(issue("1", "me-a"), issue("2", "other-a"))),
                part("me-b", issues = listOf(issue("3", "me-b"), issue("4", null))),
            ),
        )
        assertEquals("me-a", merged.me)
        assertEquals(listOf("me-a", "other-a", "me-a", null), merged.issues.map { it.assigneeId })
        val status = HomeWidgets.Status("s", "unstarted", "#000000", 0.0)
        val mine = HomeWidgets.myIssuesWidget(
            merged.me!!,
            emptyList(),
            listOf("1", "2", "3", "4").map { status.copy(id = "s-$it") },
            merged.issues,
            10,
        )
        assertEquals(setOf("1", "3"), mine.rows.map { it.id }.toSet())
    }

    @Test
    fun `needs you cards are newest first across servers, statuses and locked roots united`() {
        val look = WidgetStatusLook(HomeWidgets.Status("x", "started", "#111111", 0.0), "icon")
        val merged = mergeWidgetData(
            listOf(
                part("me-a", cards = listOf(card("a1") to "2026-12-15T10:00:00Z", card("a2") to "2026-12-15T08:00:00Z"), statuses = mapOf("x" to look), locked = setOf("r-a1")),
                part("me-b", cards = listOf(card("b1") to "2026-12-15T09:00:00Z"), statuses = mapOf("y" to look), locked = setOf("r-b1")),
            ),
        )
        assertEquals(listOf("a1", "b1", "a2"), merged.needsYou.map { it.messageId })
        assertEquals(listOf("2026-12-15T10:00:00Z", "2026-12-15T09:00:00Z", "2026-12-15T08:00:00Z"), merged.needsYouAt)
        assertEquals(setOf("x", "y"), merged.statuses.keys)
        assertEquals(setOf("r-a1", "r-b1"), merged.lockedRoots)
    }
}
