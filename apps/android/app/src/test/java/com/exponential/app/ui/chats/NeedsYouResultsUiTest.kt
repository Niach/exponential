package com.exponential.app.ui.chats

import com.exponential.app.domain.Chats
import com.exponential.app.domain.NeedsYou
import com.exponential.app.domain.ResultsTab
import com.exponential.app.domain.SessionScreen
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.contractFixtureJson
import com.exponential.app.navigation.Routes
import com.exponential.app.ui.styleguide.NEEDS_YOU_SPECIMEN_CASES
import com.exponential.app.ui.styleguide.RESULTS_SPECIMEN
import com.exponential.app.ui.styleguide.needsYouSpecimenEntries
import com.exponential.app.ui.chat.resultPictureSet
import com.exponential.app.ui.chat.resultThumbWidth
import com.exponential.app.ui.chats.chatDisplayedRows
import com.exponential.app.ui.chats.needsYouRead
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Test

/** #FEED-191 the Android hosts of needs-you.json + results-tab.json: where a row
 *  opens, the older tab links, the specimens = the fixtures (their `specimen`). */
class NeedsYouResultsUiTest {

    private fun row(opens: NeedsYou.Opens) = NeedsYou.Row(
        messageId = "m1", sessionId = "s1", rootId = "r1", kind = NeedsYou.Kind.Question, opens = opens,
        title = "t", chat = "c", meta = "", age = "1m", createdAt = "2027-01-15T07:36:00.000Z",
    )

    @Test
    fun `a row opens by opens`() {
        assertEquals("chat/r1?tab=plan&plan=m1", Routes.needsYou(row(NeedsYou.Opens.Plan)))
        assertEquals("chat/r1?card=m1", Routes.needsYou(row(NeedsYou.Opens.Card)))
    }

    @Test
    fun `an older stories or guide link lands on Results`() {
        // #EXP-1732: THE session screen's `legacyTabs` (session-screen.json).
        // #EXP-1834: an empty Results tab is disabled, so the tree has results.
        fun active(tab: String?) = SessionScreen.screen(SessionScreen.Kind.Session, false, tab, null, SessionScreen.Counts(results = 1)).active
        assertEquals(SessionScreen.Tab.Results, active("stories"))
        assertEquals(SessionScreen.Tab.Results, active("guide"))
        assertEquals(SessionScreen.Tab.Results, active("results"))
        assertEquals(SessionScreen.Tab.Chat, active("plan"))
        assertEquals(SessionScreen.Tab.Chat, active(null))
    }

    @Test
    fun `a thumbnail is as wide as its aspect, capped, 4 by 3 unknown`() {
        fun picture(width: Double?, height: Double?) = ResultsTab.Picture("p", "a", width, height, null)
        assertEquals(320, resultThumbWidth(picture(1600.0, 1000.0)))
        assertEquals(111, resultThumbWidth(picture(1179.0, 2556.0)))
        assertEquals(320, resultThumbWidth(picture(null, null)))
        assertEquals(240, resultThumbWidth(picture(1000.0, 1000.0)))
    }

    @Test
    fun `a picture opens THE lightbox over that result's pictures at its index`() {
        val set = resultPictureSet(RESULTS_SPECIMEN[0], 1)
        assertEquals(1, set.start)
        assertEquals(listOf("/api/attachments/att-w", "/api/attachments/att-i"), set.items.map { it.src })
    }

    private fun nullable(value: String?): JsonElement = value?.let(::JsonPrimitive) ?: JsonNull

    @Test
    fun `the needs-you specimen is specimenCases`() {
        val fixture = Json.parseToJsonElement(contractFixtureJson("needs-you.json")).jsonObject
        assertEquals(fixture.getValue("specimenCases"), Json.parseToJsonElement(NEEDS_YOU_SPECIMEN_CASES))
        assertEquals(listOf(0, 0, 3), needsYouSpecimenEntries().map { it.initialStep })
    }

    @Test
    fun `the results-tab specimen is cases 1 expected`() {
        val fixture = Json.parseToJsonElement(contractFixtureJson("results-tab.json")).jsonObject
        val expected = fixture.getValue("cases").jsonArray[1].jsonObject.getValue("expected")
        val actual = JsonArray(
            RESULTS_SPECIMEN.map { result ->
                buildJsonObject {
                    put("id", result.id)
                    put("sessionId", result.sessionId)
                    put("sessionName", result.sessionName)
                    put("createdAt", result.createdAt)
                    put("age", result.age)
                    put("title", result.title)
                    put("description", nullable(result.description))
                    put(
                        "pictures",
                        JsonArray(
                            result.pictures.map { picture ->
                                buildJsonObject {
                                    put("label", picture.label)
                                    put("attachmentId", picture.attachmentId)
                                    put("width", picture.width?.toLong())
                                    put("height", picture.height?.toLong())
                                    put("caption", nullable(picture.caption))
                                }
                            },
                        ),
                    )
                    put("surface", result.surface)
                }
            },
        )
        assertEquals(expected, actual)
    }

    private fun chat(id: String, group: SessionTree.ChatsGroupKey, unread: Int = 0) = Chats.ChatRow(
        sessionId = id, teamId = "t", title = id, deviceId = null, group = group, lead = Chats.ChatLead.Waiting,
        preview = Chats.ChatPreview("text", ""), activityAt = "", time = "", unreadCount = unread,
        needsYou = false, busy = false, word = null,
    )

    @Test
    fun `selection order is the displayed order, the Archived page flat`() {
        val rows = listOf(
            chat("plain", SessionTree.ChatsGroupKey.Recent),
            chat("unread", SessionTree.ChatsGroupKey.Recent, unread = 1),
            chat("working", SessionTree.ChatsGroupKey.Running),
            chat("waiting", SessionTree.ChatsGroupKey.NeedsYou),
        )
        assertEquals(
            listOf("waiting", "working", "unread", "plain"),
            chatDisplayedRows(rows, Chats.ChatListView.List).map { it.sessionId },
        )
        assertEquals(
            listOf("plain", "unread", "working", "waiting"),
            chatDisplayedRows(rows, Chats.ChatListView.Archived).map { it.sessionId },
        )
    }

    private fun session(id: String, team: String = "t1", agentId: String? = null) = SessionTree.Session(
        id = id, teamId = team, parentId = null, rootId = id, userId = "me", status = "running", busy = false,
        needsInput = false, blocked = null, shared = true, title = id, guide = null, startedAt = null, endedAt = null,
        createdAt = "2027-01-15T07:00:00.000Z", updatedAt = "2027-01-15T07:00:00.000Z", agentId = agentId,
    )

    private fun waiting(id: String, sessionId: String, kind: String) = SessionTree.Message(
        id = id, sessionId = sessionId, authorKind = "agent", authorId = null, body = "",
        card = Json.parseToJsonElement("""{"kind":"$kind","question":"Which?","options":["A"],"plan":"# P"}""").jsonObject,
        answeredAt = null, consumedAt = null, createdAt = "2027-01-15T07:00:00.000Z", authorSessionId = sessionId,
    )

    @Test
    fun `one read spans the teams, names an agent conversation by its agent`() {
        val read = needsYouRead(
            sessions = listOf(session("s1"), session("elsewhere", team = "t2"), session("agent", agentId = "a1"), session("gone", team = "left").copy(userId = "other")),
            links = emptyList(),
            issues = emptyList(),
            messages = listOf(
                waiting("q1", "s1", "question"),
                waiting("q2", "elsewhere", "question"),
                waiting("q3", "agent", "question"),
                // A team the viewer left: not theirs.
                waiting("q4", "gone", "question"),
            ),
            definitions = listOf(SessionTree.AgentDefinition("a1", "t1", "Triage", null, null, 0.0)),
            teams = listOf(team("t1"), team("t2")),
            me = "me",
            now = 1_800_000_000_000L,
        )
        val rows = read.rows
        assertEquals(listOf("q3", "q2", "q1"), rows.map { it.messageId })
        assertEquals("Triage", rows[0].chat)
        assertEquals(
            com.exponential.app.domain.NavBadges.NeedsYouCounts(4, mapOf("t1" to 2, "t2" to 1)),
            read.counts(installs = 1),
        )
    }

    private fun team(id: String) = com.exponential.app.data.db.TeamEntity(
        id = id, name = id, slug = id, createdAt = "", updatedAt = "",
    )

    // A team chat's question mirrored into the Assistant's chat (its home is
    // no member team): one row, the origin's, counted in its team only.
    @Test
    fun `an ask mirrored into the Assistant's chat is one row of its origin's team`() {
        val mirror = SessionTree.Message(
            id = "m1", sessionId = "assistant", authorKind = "agent", authorId = null, body = "",
            card = Json.parseToJsonElement(
                """{"kind":"ask","sessionId":"s1","messageId":"q1","question":"Which?","options":["A"]}""",
            ).jsonObject,
            answeredAt = null, consumedAt = null, createdAt = "2027-01-15T07:00:00.000Z", authorSessionId = "s1",
        )
        val read = needsYouRead(
            sessions = listOf(session("s1"), session("assistant", team = "home", agentId = "a1")),
            links = emptyList(), issues = emptyList(),
            messages = listOf(waiting("q1", "s1", "question"), mirror, waiting("own", "assistant", "question")),
            definitions = listOf(SessionTree.AgentDefinition("a1", "home", "Assistant", null, null, 0.0)),
            teams = listOf(team("t1"), team("t2")),
            me = "me", now = 1_800_000_000_000L,
        )
        assertEquals(setOf("q1", "own"), read.rows.map { it.messageId }.toSet())
        assertEquals(
            com.exponential.app.domain.NavBadges.NeedsYouCounts(2, mapOf("t1" to 1, "t2" to 0)),
            read.counts(installs = 0),
        )
    }

    private fun full(id: String, answeredAt: String? = null, card: String = """{"kind":"question","question":"Which?","options":["A"]}""") =
        waiting(id, "s1", "question").copy(card = Json.parseToJsonElement(card).jsonObject, answeredAt = answeredAt)

    // #EXP-2779 (needs-you.json LIST): the digest lags behind the answer, the
    // full message does not.
    @Test
    fun `an already answered card named by a stale digest is not listed`() {
        val digest = listOf(waiting("open", "s1", "question"), waiting("done", "s1", "plan"))
        val rows = needsYouRead(
            sessions = listOf(session("s1")), links = emptyList(), issues = emptyList(), messages = digest,
            definitions = emptyList(), teams = listOf(team("t1")), me = "me", now = 1_800_000_000_000L,
        ).rows
        assertEquals("the digest still names both", setOf("open", "done"), rows.map { it.messageId }.toSet())
        val entries = needsYouEntries(
            rows,
            listOf(full("open"), full("done", answeredAt = "2027-01-15T07:05:00.000Z", card = """{"kind":"plan","pages":[],"decision":"approved"}""")),
            read = setOf("open", "done"),
        )
        assertEquals(listOf("open"), entries.map { it.row.messageId })
        assertEquals("open", entries.single().ask?.id)
    }

    @Test
    fun `a card on its way loads, an unreadable one is its shell`() {
        val rows = listOf("new", "gone", "mirror", "locked", "shown").map { row(NeedsYou.Opens.Card).copy(messageId = it) }
        val entries = needsYouEntries(
            rows,
            listOf(
                full("mirror", card = """{"kind":"ask","sessionId":"x","messageId":"y"}"""),
                full("locked").copy(locked = "no-key"),
                full("shown"),
            ),
            read = setOf("gone", "mirror", "locked", "shown"),
        )
        assertEquals(rows.map { it.messageId }, entries.map { it.row.messageId })
        assertEquals(listOf("new"), entries.filter { it.loading }.map { it.row.messageId })
        assertEquals(listOf("shown"), entries.filter { it.ask != null }.map { it.row.messageId })
    }
}
