package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2547 (P6a of #EXP-2408): the Chats list is the shared core's
 * ([ChatsIndex], domain-ffi `session_index`); its Kotlin ports are gone.
 * The rules replay in Rust (`domain`: chat-list.json, chats.json,
 * nav-badges.json; `domain-ffi` `tests_session.rs`: the index against
 * them, patched step by step). This is the thin replay THROUGH the binding:
 * chat-list.json's trees (`cases`, `recentCases`) list as the fixture groups
 * them, chats.json's `previewCases` preview as it says, and a sync sends
 * only what changed.
 */
class ChatsIndexTest {
    private fun fixture(name: String): JsonObject = Json.parseToJsonElement(contractFixtureJson(name)).jsonObject

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.bool(key: String): Boolean = (this[key] as? JsonPrimitive)?.booleanOrNull ?: false

    private fun JsonObject.list(key: String): List<JsonObject> = (this[key] as? JsonArray).orEmpty().map { it.jsonObject }

    private fun session(json: JsonObject) = SessionTree.Session(
        id = json.str("id")!!,
        teamId = json.str("teamId")!!,
        parentId = json.str("parentId"),
        rootId = json.str("rootId") ?: json.str("id")!!,
        userId = json.str("userId").orEmpty(),
        status = json.str("status")!!,
        busy = json.bool("busy"),
        needsInput = json.bool("needsInput"),
        blocked = (json["blocked"] as? JsonObject)?.let { SessionTree.Blocked(kind = it.str("kind"), resumeSince = it.str("resumeSince")) },
        shared = json.bool("shared"),
        title = json.str("title"),
        guide = null,
        startedAt = json.str("startedAt"),
        endedAt = json.str("endedAt"),
        createdAt = json.str("createdAt")!!,
        updatedAt = json.str("updatedAt")!!,
        deviceId = json.str("deviceId"),
        agentId = json.str("agentId"),
        appId = json.str("appId"),
        watching = json.list("watching").map { SessionTree.Watching(it.str("id")!!, it.str("kind").orEmpty(), it.str("subjectId"), it.str("label").orEmpty()) },
    )

    /** A fixture's messages as the digests holding them (each a `waits` entry: kept whole, once). */
    private fun digests(messages: List<JsonObject>): List<ChatsIndex.Digest> =
        messages.groupBy { it.str("sessionId")!! }.map { (sessionId, rows) ->
            val waits = buildJsonArray {
                rows.forEachIndexed { i, m ->
                    add(
                        buildJsonObject {
                            put("id", m.str("id") ?: "m-$sessionId-$i")
                            put("authorKind", m.str("authorKind").orEmpty())
                            put("body", m.str("body").orEmpty())
                            put("createdAt", m.str("createdAt").orEmpty())
                            for (key in listOf("authorId", "authorSessionId", "answeredAt", "locked")) m.str(key)?.let { put(key, it) }
                            (m["card"] as? JsonObject)?.let { put("card", it) }
                        },
                    )
                }
            }
            ChatsIndex.Digest(sessionId, buildJsonObject { put("waits", waits) }.toString(), null)
        }

    private fun rows(input: JsonObject, sessions: List<SessionTree.Session>, viewer: String? = null, members: Map<String, String> = emptyMap()) =
        ChatsIndex.Rows(
            sessions = sessions,
            links = input.list("sessionIssues").map { SessionTree.SessionIssue(it.str("sessionId")!!, it.str("issueId")!!, it["sortOrder"]?.jsonPrimitive?.doubleOrNull ?: 0.0) },
            issues = input.list("issues").map { SessionTree.Issue(it.str("id")!!, it.str("identifier").orEmpty(), it.str("title").orEmpty()) },
            reads = input.list("reads").map { SessionTree.SessionRead(it.str("sessionId")!!, it.str("readAt").orEmpty(), it.str("archivedAt")) },
            pullRequests = emptyList(),
            digests = digests(input.list("messages")),
            members = members,
            devices = emptyMap(),
            viewer = viewer,
        )

    private fun ms(iso: String) = java.time.Instant.parse(iso).toEpochMilli()

    @Test
    fun theFixturesTreesListAsTheFixtureGroupsThem() {
        val list = fixture("chat-list.json")
        val cases = list.list("cases") + list.list("recentCases")
        assertTrue(cases.size > 5)
        for (case in cases) {
            val name = case.str("name")!!
            val input = case.getValue("input").jsonObject
            // The index lists every team: a team's case holds its team's trees.
            val team = input.str("teamId")
            val sessions = input.list("sessions").map(::session).filter { team == null || it.teamId == team || it.parentId != null }
            val now = input.str("now")?.let(::ms) ?: ms("2030-01-01T00:00:00Z")
            ChatsIndex().use { index ->
                index.sync(rows(input, sessions))
                val rows = (index.chats(Chats.ChatListView.List, now, 0).rows + index.chats(Chats.ChatListView.Archived, now, 0).rows)
                    .sortedWith(compareByDescending<Chats.ChatRow> { ms(it.activityAt) }.thenBy { it.sessionId })
                val expected = case.getValue("expected").jsonArray
                // `recentCases`: the Recent band's ids.
                if (expected.firstOrNull() is JsonPrimitive) {
                    assertEquals(name, expected.map { it.jsonPrimitive.content }, rows.filter { it.group == SessionTree.ChatsGroupKey.Recent }.map { it.sessionId })
                    return@use
                }
                val groups = expected.map { it.jsonObject }
                for (group in groups) {
                    val key = SessionTree.ChatsGroupKey.entries.first { it.wire == group.str("key") }
                    val want = group.list("rows").map { r ->
                        listOf(r.str("sessionId"), r.str("teamId"), r.str("title"), r.str("deviceId"), r.bool("busy"), r.bool("needsYou"), r.bool("unread"), r.str("activityAt"), (r["wall"] as? JsonObject)?.str("kind"))
                    }
                    val got = rows.filter { it.group == key }.map { r ->
                        listOf(r.sessionId, r.teamId, r.title, r.deviceId, r.busy, r.needsYou, r.unreadCount > 0, r.activityAt, r.wallKind)
                    }
                    assertEquals("$name: ${group.str("key")}", want, got)
                }
                assertEquals(name, groups.sumOf { it.list("rows").size }, rows.size)
            }
        }
    }

    @Test
    fun thePreviewCasesPreviewThroughTheCore() {
        val cases = fixture("chats.json").list("previewCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val name = case.str("name")!!
            val input = case.getValue("input").jsonObject
            val root = input.str("rootId")!!
            val base = SessionTree.Session(
                id = root, teamId = "t", parentId = null, rootId = root, userId = "u", status = "idle",
                busy = input.bool("busy"), needsInput = input.bool("needsYou"), blocked = null, shared = true, title = null, guide = null,
                startedAt = null, endedAt = null, createdAt = "2026-10-13T10:00:00.000Z", updatedAt = "2026-10-13T10:00:00.000Z",
            )
            val messages = input.list("messages")
            // The sessions the viewer holds: the case's list, else (no check) every origin it names.
            val held = (input["visibleSessionIds"] as? JsonArray)?.map { it.jsonPrimitive.content }
                ?: messages.flatMap { listOfNotNull((it["card"] as? JsonObject)?.str("sessionId"), it.str("authorSessionId")) }
            val others = held.distinct().filter { it != root }.map { base.copy(id = it, rootId = it, status = "ended", busy = false, needsInput = false) }
            val members = (input["members"] as? JsonObject)?.mapValues { it.value.jsonPrimitive.content }.orEmpty()
            ChatsIndex().use { index ->
                index.sync(rows(buildJsonObject { put("messages", JsonArray(messages.filter { it.str("sessionId") == root })) }, listOf(base) + others, input.str("me"), members))
                val row = index.chats(Chats.ChatListView.List, ms("2026-10-14T10:00:00Z"), 0).rows.first { it.sessionId == root }
                val expected = case.getValue("expected").jsonObject
                assertEquals(name, Chats.ChatPreview(expected.str("kind")!!, expected.str("text")!!), row.preview)
            }
        }
    }

    /** A sync after a one-row change sends that row; the list answers with
     *  the kept rows as the same instances. */
    @Test
    fun aChangeCrossesAloneAndUnchangedRowsKeepTheirInstances() {
        val t = "2026-11-27T10:00:00.000Z"
        fun s(id: String, title: String) = SessionTree.Session(
            id = id, teamId = "t", parentId = null, rootId = id, userId = "u", status = "idle", busy = false, needsInput = false,
            blocked = null, shared = true, title = title, guide = null, startedAt = null, endedAt = null, createdAt = t, updatedAt = t,
        )
        val a = s("a", "Alpha")
        val b = s("b", "Beta")
        fun rows(sessions: List<SessionTree.Session>) = ChatsIndex.Rows(sessions, emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), emptyMap(), emptyMap(), "u")
        ChatsIndex().use { index ->
            val v1 = index.sync(rows(listOf(a, b)))
            assertEquals(v1, index.sync(rows(listOf(a, b))))
            val first = index.chats(Chats.ChatListView.List, ms(t), 0)
            index.sync(rows(listOf(a, b.copy(title = "Beta 2"))))
            val second = index.chats(Chats.ChatListView.List, ms(t), 0)
            assertTrue(first.rows.first { it.sessionId == "a" } === second.rows.first { it.sessionId == "a" })
            assertEquals("Beta 2", second.rows.first { it.sessionId == "b" }.title)
            index.sync(rows(listOf(a)))
            assertEquals(listOf("a"), index.chats(Chats.ChatListView.List, ms(t), 0).rows.map { it.sessionId })
        }
    }

    @Test
    fun aBigFirstSyncCrossesInSmallFramesAndListsEveryChat() {
        // #ERR-45 (ANDROID-2N/2S, 0.14.171): Chats' first sync sent every
        // session and digest in ONE DcFast frame (32 MiB on a large
        // account), and the thread kept that frame for good.
        val body = "y".repeat(3_000)
        val sessions = (0 until 1_500).map { i ->
            SessionTree.Session(
                id = "s$i", teamId = "t1", parentId = null, rootId = "s$i", userId = "u1", status = "idle",
                busy = false, needsInput = false, blocked = null, shared = true, title = "Chat $i", guide = null,
                startedAt = null, endedAt = null, createdAt = "2026-12-01T10:00:00Z", updatedAt = "2026-12-01T10:00:00Z",
                deviceId = null, agentId = null, appId = null, watching = emptyList(),
            )
        }
        val digests = sessions.map { s ->
            val waits = buildJsonArray {
                add(
                    buildJsonObject {
                        put("id", "m-${s.id}")
                        put("authorKind", "agent")
                        put("body", body)
                        put("createdAt", "2026-12-01T10:00:00Z")
                    },
                )
            }
            ChatsIndex.Digest(s.id, buildJsonObject { put("waits", waits) }.toString(), null)
        }
        val now = ms("2026-12-02T00:00:00Z")
        ChatsIndex().use { index ->
            index.sync(ChatsIndex.Rows(sessions, emptyList(), emptyList(), emptyList(), emptyList(), digests, emptyMap(), emptyMap(), "u1"))
            val listed = index.chats(Chats.ChatListView.List, now, 0).rows.size + index.chats(Chats.ChatListView.Archived, now, 0).rows.size
            assertEquals(1_500, listed)
        }
        val kept = at.exponential.domain.ffi.DcFastCall.current().out.capacity()
        assertTrue("the frame kept $kept bytes", kept <= 256 * 1024)
    }
    private fun twoChats(): ChatsIndex.Rows {
        val t = "2026-11-27T10:00:00.000Z"
        fun s(id: String) = SessionTree.Session(
            id = id, teamId = "t", parentId = null, rootId = id, userId = "u", status = "idle", busy = false, needsInput = false,
            blocked = null, shared = true, title = "Chat $id", guide = null, startedAt = null, endedAt = null, createdAt = t, updatedAt = t,
        )
        return ChatsIndex.Rows(listOf(s("a"), s("b")), emptyList(), emptyList(), emptyList(), emptyList(), emptyList(), emptyMap(), emptyMap(), "u")
    }

    @Test
    fun aReadAfterCloseKeepsItsLastAnswerAndNeverThrows() {
        // #ERR-49 (ANDROID-33, Pixel 7, 0.14.171): a list read still running
        // on Dispatchers.Default after ChatsViewModel.onCleared closed the
        // index asked the core for index -1; its Stale answer ("session
        // index: no index -1") was uncaught and crashed the app.
        val now = ms("2026-11-27T10:00:00.000Z")
        val index = ChatsIndex()
        index.sync(twoChats())
        val list = index.chats(Chats.ChatListView.List, now, 0)
        val badges = index.badges(now)
        index.close()
        assertEquals(list, index.chats(Chats.ChatListView.List, now, 0))
        assertEquals(badges, index.badges(now))
        index.sync(twoChats())
        index.close()
    }

    @Test
    fun anIndexTheCoreLostIsRebuiltFromTheLastRows() {
        // #ERR-49: any core error on a read rebuilds the index from the rows
        // last synced and answers again (here the core dropped the handle).
        val now = ms("2026-11-27T10:00:00.000Z")
        ChatsIndex().use { index ->
            index.sync(twoChats())
            val list = index.chats(Chats.ChatListView.List, now, 0)
            val badges = index.badges(now)
            val handle = ChatsIndex::class.java.getDeclaredField("handle").apply { isAccessible = true }
                .get(index) as java.util.concurrent.atomic.AtomicLong
            assertTrue(at.exponential.domain.ffi.DcFast.sessionIndexDrop(handle.get()))
            assertEquals(list.rows.map { it.sessionId }, index.chats(Chats.ChatListView.List, now, 0).rows.map { it.sessionId })
            assertTrue(handle.get() > 0)
            at.exponential.domain.ffi.DcFast.sessionIndexDrop(handle.get())
            assertEquals(badges, index.badges(now))
            index.sync(twoChats())
            assertEquals(list.rows.map { it.sessionId }, index.chats(Chats.ChatListView.List, now, 0).rows.map { it.sessionId })
        }
    }
}
