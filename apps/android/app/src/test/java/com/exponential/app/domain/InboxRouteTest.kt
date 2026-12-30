package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-1456: [InboxRoute] replays `fixtures/inbox-route.json` (TS
 * `inbox-route.test.ts`, desktop `domain::inbox_route`, iOS `InboxRoute.swift`).
 */
class InboxRouteTest {

    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("inbox-route.json")).jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonElement?.orNullStr(): String? = this?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    @Test
    fun `every row case matches the fixture`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val row = case.getValue("row").jsonObject
            val e = case.getValue("expected").jsonObject
            val expected = when (e.str("kind")) {
                "issue" -> InboxRoute.RowTarget.Issue(e.str("issueId")!!, results = e["face"].orNullStr() == "results")
                "session" -> InboxRoute.RowTarget.Session(e.str("sessionId")!!)
                "device" -> InboxRoute.RowTarget.Device(e.str("deviceId")!!)
                "app" -> InboxRoute.RowTarget.App(appOf(e))
                "none" -> InboxRoute.RowTarget.None
                else -> error("unknown kind in ${case.str("name")}")
            }
            assertEquals(
                case.str("name"),
                expected,
                InboxRoute.inboxRowTarget(
                    row.str("type"), row.str("issueId"), row.str("sessionId"), row.str("deviceId"),
                    InboxRoute.appTarget(row.str("appId"), row.str("appScreen"), row["appParams"]?.takeUnless { it is JsonNull }?.toString()),
                ),
            )
        }
    }

    private fun appOf(e: JsonObject) = InboxRoute.AppTarget(
        e.str("appId")!!,
        e.str("screen"),
        e.getValue("params").jsonObject.mapValues { it.value.jsonPrimitive.content },
    )

    /** #VAPP-356: the app screen a tapped push opens. */
    @Test
    fun `every push app case matches the fixture`() {
        val keys = fixture.getValue("pushAppKeys").jsonObject
        assertEquals(InboxRoute.PushAppKeys.APP_ID, keys.str("appId"))
        assertEquals(InboxRoute.PushAppKeys.SCREEN, keys.str("screen"))
        assertEquals(InboxRoute.PushAppKeys.PARAMS, keys.str("params"))
        val cases = fixture.getValue("pushAppCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val data = case.getValue("data").jsonObject.mapValues { it.value.jsonPrimitive.content }
            val expected = case["expected"]?.takeUnless { it is JsonNull }?.jsonObject?.let(::appOf)
            assertEquals(case.str("name"), expected, InboxRoute.pushAppTarget(data))
        }
    }

    /** #EXP-1987: which team's inbox lists a row (`listCases`, TS `inboxRowListed`). */
    @Test
    fun `every list case matches the fixture`() {
        val cases = fixture.getValue("listCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val row = case.getValue("row").jsonObject
            assertEquals(
                case.str("name"),
                case.getValue("expected").jsonPrimitive.content.toBoolean(),
                InboxRoute.inboxRowListed(
                    type = row.str("type"),
                    rowTeamId = row.str("teamId"),
                    issueId = row.str("issueId"),
                    teamId = case.str("teamId"),
                    teamIds = case.getValue("teamIds").jsonArray.map { it.jsonPrimitive.content },
                ),
            )
        }
    }

    @Test
    fun `every session case matches the fixture`() {
        val cases = fixture.getValue("sessionCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val s = case.getValue("session").jsonObject
            val e = case.getValue("expected").jsonObject
            val expected = when (e.str("kind")) {
                "agent" -> InboxRoute.SessionTarget.Agent(e.str("agentId")!!)
                "chat" -> InboxRoute.SessionTarget.Chat(e.str("chatId")!!, e.str("sessionId"))
                "session" -> InboxRoute.SessionTarget.Session(e.str("sessionId")!!)
                else -> error("unknown kind in ${case.str("name")}")
            }
            assertEquals(
                case.str("name"),
                expected,
                InboxRoute.sessionTarget(
                    id = s.str("id")!!,
                    rootId = s.str("rootId"),
                    agentId = s.str("agentId"),
                    userId = s.str("userId"),
                    viewerId = case.str("viewerId"),
                    groupChat = s["groupChat"]?.jsonPrimitive?.booleanOrNull ?: false,
                ),
            )
        }
    }

    // #EXP-2974 NEEDS YOU FIRST.
    @Test
    fun `the needs you section matches the fixture`() {
        val spec = fixture.getValue("needsYou").jsonObject
        val copy = spec.getValue("copy").jsonObject
        val ids = spec.getValue("testIds").jsonObject
        assertEquals(spec.str("max"), "${InboxRoute.NeedsYouSpec.MAX}")
        assertEquals(copy.str("title"), InboxRoute.NeedsYouSpec.TITLE)
        assertEquals(copy.str("viewAll"), InboxRoute.NeedsYouSpec.VIEW_ALL)
        assertEquals(copy.str("updates"), InboxRoute.NeedsYouSpec.UPDATES)
        assertEquals(ids.str("section"), InboxRoute.NeedsYouSpec.SECTION_ID)
        assertEquals(ids.str("row"), InboxRoute.NeedsYouSpec.ROW_ID)
        assertEquals(ids.str("viewAll"), InboxRoute.NeedsYouSpec.VIEW_ALL_ID)
        assertEquals(ids.str("updates"), InboxRoute.NeedsYouSpec.UPDATES_ID)
        val cases = fixture.getValue("needsYouCases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val teams = HashMap<String, String?>()
            val rows = case.getValue("rows").jsonArray.map { it.jsonObject }.map { row ->
                teams[row.str("messageId")!!] = row.str("teamId")
                NeedsYou.Row(
                    messageId = row.str("messageId")!!, sessionId = "s", rootId = "s",
                    kind = NeedsYou.Kind.entries.first { it.wire == row.str("kind") }, opens = NeedsYou.Opens.Card,
                    title = row.str("title")!!, chat = row.str("chat")!!, meta = "", age = row.str("age")!!, createdAt = "",
                )
            }
            val expected = case["expected"]?.takeUnless { it is JsonNull }?.jsonObject?.let { e ->
                InboxRoute.NeedsYouSection(
                    count = e.str("count")!!.toInt(),
                    rows = e.getValue("rows").jsonArray.map { it.jsonObject }.map {
                        InboxRoute.NeedsYouRow(it.str("messageId")!!, it.str("icon")!!, it.str("label")!!, it.str("title")!!, it.str("age")!!)
                    },
                )
            }
            assertEquals(case.str("name"), expected, InboxRoute.inboxNeedsYou(rows, case.str("teamId")) { teams[it.messageId] })
        }
    }
}
