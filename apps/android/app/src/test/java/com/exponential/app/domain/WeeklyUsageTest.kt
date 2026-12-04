package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-2370: [WeeklyUsage] replays `fixtures/weekly-usage.json` (TS
 * `weekly-usage.ts`, desktop `domain::weekly_usage`, iOS `WeeklyUsage.swift`):
 * every case by name, the WHOLE expected value, plus the copy, ids and tones.
 */
class WeeklyUsageTest {

    private val json = Json { ignoreUnknownKeys = true }

    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("weekly-usage.json")).jsonObject
    }

    /** JSON → plain values, every number a Double (72 == 72.0). */
    private fun plain(element: JsonElement): Any? = when (element) {
        is JsonNull -> null
        is JsonObject -> element.mapValues { plain(it.value) }
        is JsonArray -> element.map(::plain)
        is JsonPrimitive -> when {
            element.isString -> element.content
            element.booleanOrNull != null -> element.booleanOrNull
            else -> element.doubleOrNull
        }
    }

    private fun plain(view: WeeklyUsage.View?): Any? = view?.let { v ->
        mapOf(
            "title" to v.title,
            "percent" to v.percent.toDouble(),
            "headline" to v.headline,
            "severity" to v.severity,
            "bar" to v.bar.map { mapOf("key" to it.key, "tone" to it.tone, "percent" to it.percent) },
            "rows" to v.rows.map { mapOf("key" to it.key, "label" to it.label, "tone" to it.tone, "share" to it.share) },
            "resetsAt" to v.resetsAt,
            "resets" to v.resets,
            "blocked" to v.blocked,
            "alert" to v.alert?.let { a ->
                mapOf(
                    "title" to a.title,
                    "detail" to a.detail,
                    "actions" to a.actions.map { mapOf("id" to it.id, "label" to it.label) },
                )
            },
            "sendDisabled" to v.sendDisabled,
        )
    }

    @Test
    fun `copy ids tones and thresholds match the fixture`() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.getValue("title").jsonPrimitive.content, WeeklyUsage.TITLE)
        assertEquals(copy.getValue("alertTitle").jsonPrimitive.content, WeeklyUsage.ALERT_TITLE)
        assertEquals(copy.getValue("upgrade").jsonPrimitive.content, WeeklyUsage.UPGRADE)
        assertEquals(copy.getValue("ownAccount").jsonPrimitive.content, WeeklyUsage.OWN_ACCOUNT)
        assertEquals(copy.getValue("resets").jsonPrimitive.content, WeeklyUsage.RESETS)
        val ids = fixture.getValue("testIds").jsonObject
        assertEquals(ids.getValue("section").jsonPrimitive.content, WeeklyUsage.TestIds.SECTION)
        assertEquals(ids.getValue("bar").jsonPrimitive.content, WeeklyUsage.TestIds.BAR)
        assertEquals(ids.getValue("row").jsonPrimitive.content, WeeklyUsage.TestIds.ROW)
        assertEquals(ids.getValue("alert").jsonPrimitive.content, WeeklyUsage.TestIds.ALERT)
        assertEquals(fixture.getValue("upgradeUrl").jsonPrimitive.content, WeeklyUsage.UPGRADE_URL)
        assertEquals(fixture.getValue("tones").jsonArray.map { it.jsonPrimitive.content }, WeeklyUsage.TONES)
        val thresholds = fixture.getValue("thresholds").jsonObject
        assertEquals(thresholds.getValue("warning").jsonPrimitive.int, WeeklyUsage.WARNING_AT)
        assertEquals(thresholds.getValue("danger").jsonPrimitive.int, WeeklyUsage.DANGER_AT)
    }

    @Test
    fun `every case matches the fixture`() {
        val cases = fixture.getValue("cases").jsonArray.map { it.jsonObject }
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val name = case.getValue("name").jsonPrimitive.content
            val input = case.getValue("input").jsonObject
            val feed = input["feed"]?.takeUnless { it is JsonNull }
                ?.let { json.decodeFromJsonElement(WeeklyUsage.Feed.serializer(), it) }
            val view = WeeklyUsage.view(
                WeeklyUsage.Input(
                    nowMs = WeeklyUsage.parseMs(input.getValue("now").jsonPrimitive.content)!!,
                    utcOffsetMinutes = input.getValue("utcOffsetMinutes").jsonPrimitive.int,
                    feed = feed,
                ),
            )
            assertEquals(name, plain(case.getValue("expected")), plain(view))
        }
    }

    @Test
    fun `every stub decodes as a feed`() {
        val stubs = fixture.getValue("stubs").jsonObject
        assertTrue(stubs.isNotEmpty())
        for ((name, stub) in stubs) {
            val feed = json.decodeFromJsonElement(WeeklyUsage.Feed.serializer(), stub)
            assertTrue(name, feed.usage != null)
        }
    }
}
