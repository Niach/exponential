package com.exponential.app.widget

import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.HomeWidgets
import com.exponential.app.domain.SessionTree
import com.exponential.app.ui.chats.needsYouRead
import java.time.Instant
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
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

    // ── #ERR-59: the hidden read ──

    private fun session(id: String, root: String = id) = SessionTree.Session(
        id = id, teamId = "t", parentId = root.takeIf { it != id }, rootId = root, userId = "me", status = "running",
        busy = false, needsInput = false, blocked = null, shared = true, title = "Chat $id", guide = null,
        startedAt = null, endedAt = null, createdAt = "2026-12-15T07:00:00Z", updatedAt = "2026-12-15T07:00:00Z",
    )

    private fun message(id: String, session: String, card: String?, answered: String? = null, author: String? = null) = SessionTree.Message(
        id = id, sessionId = session, authorKind = "agent", authorId = null, body = "", answeredAt = answered, consumedAt = null,
        card = card?.let { Json.parseToJsonElement(it).jsonObject }, createdAt = "2026-12-15T0$id:00:00Z", authorSessionId = author,
    )

    @Test
    fun `the kept sessions alone give the same Needs you rows as the whole account`() {
        val sessions = listOf(
            session("asks"), session("plans-root"), session("plans", "plans-root"), session("mirror"),
            session("origin", "origin-root"), session("origin-root"), session("answered"), session("quiet"),
        )
        val messages = listOf(
            message("1", "asks", """{"kind":"question","question":"Ship it?","options":[{"label":"Yes"}]}"""),
            message("2", "plans", """{"kind":"plan","title":"A plan","pages":[{"title":"One"}]}"""),
            message("3", "mirror", """{"kind":"ask","sessionId":"origin","messageId":"m9","preview":{"kind":"question","text":"Which one?"}}""", author = "origin"),
            message("4", "answered", """{"kind":"question","question":"Old?","options":[]}""", answered = "2026-12-15T09:00:00Z"),
            message("5", "quiet", null),
        )
        val team = TeamEntity(id = "t", name = "Team", slug = "team", createdAt = "2026-12-15T08:00:00Z", updatedAt = "2026-12-15T08:00:00Z")
        fun rows(kept: Set<String>?) = needsYouRead(
            sessions = sessions.filter { kept == null || it.id in kept },
            links = emptyList(), issues = emptyList(),
            messages = messages.filter { kept == null || it.sessionId in kept },
            definitions = emptyList(), teams = listOf(team), me = "me", now = 1_800_000_000_000L,
        ).rows
        val kept = waitingSessionIds(sessions, messages)
        assertEquals(setOf("asks", "plans", "plans-root", "mirror", "origin", "origin-root"), kept)
        assertEquals(3, rows(null).size)
        assertEquals(rows(null), rows(kept))
    }

    @Test
    fun `a redraw hours later shows today's ages`() {
        val data = part("me", cards = listOf(card("1") to "2026-12-15T10:00:00Z", card("2") to "not a time"))
        val later = Instant.parse("2026-12-15T15:30:00Z").toEpochMilli()
        assertEquals(listOf("5h", "1h"), data.agedAt(later).needsYou.map { it.age })
    }
}
