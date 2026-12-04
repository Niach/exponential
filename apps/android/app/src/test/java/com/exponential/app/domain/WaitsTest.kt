package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2443: [Waits] replays `fixtures/waits.json` (cases, surfaceCases), comparing WHOLE values. */
class WaitsTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("waits.json")).jsonObject }

    private fun JsonObject.str(key: String): String? = this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun nullable(value: String?): JsonElement = value?.let { JsonPrimitive(it) } ?: JsonNull

    private fun list(json: JsonObject, key: String): List<JsonObject> = json[key]?.jsonArray?.map { it.jsonObject }.orEmpty()

    private fun input(json: JsonObject) = Waits.Input(
        watches = list(json, "watches").map {
            Waits.Watch(it.str("id")!!, it.str("kind")!!, it.str("subjectId"), it.str("label")!!, it.str("status"), it.str("at"), it.str("createdAt"))
        },
        sessions = list(json, "sessions").map {
            Waits.SessionSubject(it.str("id")!!, it.str("title")!!, it.str("identifier"), it.str("state")!!, it.str("since"))
        },
        pullRequests = list(json, "pullRequests").map {
            Waits.PullRequestSubject(it.str("id")!!, it.getValue("number").jsonPrimitive.int, it.str("title")!!, it.str("state")!!, it.str("checks"))
        },
        issues = list(json, "issues").map {
            Waits.IssueSubject(it.str("id")!!, it.str("identifier")!!, it.str("title")!!, it.str("status")!!, it.str("category")!!)
        },
        query = json.str("query"),
        expanded = json["expanded"]?.jsonArray?.map { it.jsonPrimitive.content }.orEmpty(),
        now = json.getValue("now").jsonPrimitive.long,
    )

    private fun bulkJson(bulk: Waits.Bulk?): JsonElement = bulk?.let {
        buildJsonObject {
            put("label", it.label)
            put("ids", JsonArray(it.ids.map(::JsonPrimitive)))
        }
    } ?: JsonNull

    private fun rowJson(row: Waits.Row) = buildJsonObject {
        put("id", row.id)
        put("kind", row.kind)
        put("at", nullable(row.at))
        put("meta", nullable(row.meta))
        put("icon", row.icon)
        put("identifier", nullable(row.identifier))
        put("title", nullable(row.title))
        put("subtitle", row.subtitle)
        put("target", row.target?.let { t -> buildJsonObject { put("kind", t.kind); put("id", t.id) } } ?: JsonNull)
        put("menu", JsonArray(row.menu.map { m -> buildJsonObject { put("value", m.value); put("label", m.label) } }))
    }

    private fun viewJson(view: Waits.View?): JsonElement = view?.let { v ->
        buildJsonObject {
            put("strip", buildJsonObject { put("caption", v.strip.caption); put("title", v.strip.title); put("meta", nullable(v.strip.meta)) })
            put("total", v.total)
            put("folded", v.folded)
            put(
                "sections",
                JsonArray(
                    v.sections.map { s ->
                        buildJsonObject {
                            put("kind", s.kind)
                            put("title", s.title)
                            put("count", s.count)
                            put("open", s.open)
                            put("rows", JsonArray(s.rows.map(::rowJson)))
                            put("more", s.more)
                            put("moreLabel", nullable(s.moreLabel))
                            put("bulk", bulkJson(s.bulk))
                        }
                    },
                ),
            )
            put("bulk", bulkJson(v.bulk))
        }
    } ?: JsonNull

    @Test
    fun `cases replay`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val actual = viewJson(Waits.waitsView(input(case.getValue("input").jsonObject)))
            assertEquals(case.str("name"), case.getValue("expected"), actual)
        }
    }

    @Test
    fun `surface cases replay`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }.associateBy { it.str("name")!! }
        val surfaceCases = fixture.getValue("surfaceCases").jsonArray.map { it.jsonObject }
        assertTrue(surfaceCases.isNotEmpty())
        for (case in surfaceCases) {
            val source = cases.getValue(case.str("case")!!)
            val options = case.getValue("options").jsonObject
            val view = Waits.waitsView(input(source.getValue("input").jsonObject))!!
            val surface = Waits.waitsSurface(
                view,
                compact = options.getValue("compact").jsonPrimitive.boolean,
                times = options.getValue("times").jsonObject.mapValues { it.value.jsonPrimitive.content },
                query = options.str("query") ?: "",
            )
            val expected = case.getValue("expected").jsonObject
            assertEquals("${case.str("name")} body", expected.getValue("body"), surface.body)
            assertEquals("${case.str("name")} footer", expected.getValue("footer"), surface.footer ?: JsonNull)
        }
    }

    @Test
    fun `constants match the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        fun c(vararg path: String): String {
            var node: JsonElement = copy
            for (key in path) node = node.jsonObject.getValue(key)
            return node.jsonPrimitive.content
        }
        assertEquals(copy.getValue("sections").jsonObject.mapValues { it.value.jsonPrimitive.content }, Waits.Copy.SECTIONS)
        assertEquals(
            copy.getValue("counts").jsonObject.mapValues { (_, v) -> v.jsonObject.str("one")!! to v.jsonObject.str("other")!! },
            Waits.Copy.COUNTS,
        )
        assertEquals(copy.getValue("checks").jsonObject.mapValues { it.value.jsonPrimitive.content }, Waits.Copy.CHECKS)
        assertEquals(copy.getValue("pr").jsonObject.mapValues { it.value.jsonPrimitive.content }, Waits.Copy.PR)
        assertEquals(copy.getValue("open").jsonObject.mapValues { it.value.jsonPrimitive.content }, Waits.Copy.OPEN)
        val flat = mapOf(
            c("strip", "needsOne") to Waits.Copy.STRIP_NEEDS_ONE,
            c("strip", "needsMany") to Waits.Copy.STRIP_NEEDS_MANY,
            c("strip", "working") to Waits.Copy.STRIP_WORKING,
            c("needsInput") to Waits.Copy.NEEDS_INPUT,
            c("working") to Waits.Copy.WORKING,
            c("idle") to Waits.Copy.IDLE,
            c("ended") to Waits.Copy.ENDED,
            c("session") to Waits.Copy.SESSION,
            c("pullRequest") to Waits.Copy.PULL_REQUEST,
            c("wakesOnChecks") to Waits.Copy.WAKES_ON_CHECKS,
            c("wakesOnClose") to Waits.Copy.WAKES_ON_CLOSE,
            c("wakesOnStatus") to Waits.Copy.WAKES_ON_STATUS,
            c("wakesOnAnyMove") to Waits.Copy.WAKES_ON_ANY_MOVE,
            c("wakesIn") to Waits.Copy.WAKES_IN,
            c("due") to Waits.Copy.DUE,
            c("minutes") to Waits.Copy.MINUTES,
            c("hours") to Waits.Copy.HOURS,
            c("days") to Waits.Copy.DAYS,
            c("ageNow") to Waits.Copy.AGE_NOW,
            c("stop") to Waits.Copy.STOP,
            c("bulk") to Waits.Copy.BULK,
            c("bulkFolded") to Waits.Copy.BULK_FOLDED,
            c("showMore") to Waits.Copy.SHOW_MORE,
            c("search") to Waits.Copy.SEARCH,
            c("noMatch") to Waits.Copy.NO_MATCH,
            c("stopped") to Waits.Copy.STOPPED,
            c("stopFailed") to Waits.Copy.STOP_FAILED,
            c("more") to Waits.Copy.MORE,
            c("searchLabel") to Waits.Copy.SEARCH_LABEL,
        )
        for ((expected, actual) in flat) assertEquals(expected, actual)
        val icons = fixture.getValue("icons").jsonObject
        fun i(key: String) = icons.getValue(key).jsonPrimitive.content
        fun m(key: String) = icons.getValue(key).jsonObject.mapValues { it.value.jsonPrimitive.content }
        assertEquals(m("session"), Waits.Icons.SESSION)
        assertEquals(m("pr"), Waits.Icons.PR)
        assertEquals(m("checks"), Waits.Icons.CHECKS)
        assertEquals(i("unknownSession"), Waits.Icons.UNKNOWN_SESSION)
        assertEquals(i("pullRequest"), Waits.Icons.PULL_REQUEST)
        assertEquals(i("issue"), Waits.Icons.ISSUE)
        assertEquals(i("time"), Waits.Icons.TIME)
        assertEquals(i("menu"), Waits.Icons.MENU)
        assertEquals(i("open"), Waits.Icons.OPEN)
        assertEquals(i("stop"), Waits.Icons.STOP)
        assertEquals(i("noMatch"), Waits.Icons.NO_MATCH)
        val events = fixture.getValue("events").jsonObject.mapValues { it.value.jsonPrimitive.content }
        assertEquals(
            events,
            mapOf(
                "open" to Waits.Events.OPEN, "menu" to Waits.Events.MENU, "search" to Waits.Events.SEARCH,
                "more" to Waits.Events.MORE, "bulk" to Waits.Events.BULK, "toggle" to Waits.Events.TOGGLE,
            ),
        )
        val rules = fixture.getValue("rules").jsonObject.mapValues { it.value.jsonPrimitive.int }
        assertEquals(
            rules,
            mapOf(
                "foldAbove" to Waits.Rules.FOLD_ABOVE, "foldRows" to Waits.Rules.FOLD_ROWS,
                "idleMinutes" to Waits.Rules.IDLE_MINUTES, "soonMinutes" to Waits.Rules.SOON_MINUTES,
            ),
        )
    }
}
