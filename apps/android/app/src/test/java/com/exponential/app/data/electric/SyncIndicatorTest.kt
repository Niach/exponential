package com.exponential.app.data.electric

import com.exponential.app.domain.contractFixtureJson
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #EXP-2555: [syncIndicator] replays `fixtures/sync-indicator.json`, like the
 * TS reference, desktop `sync::activity::sync_indicator` and iOS ExpCore.
 */
class SyncIndicatorTest {
    private val fixture by lazy { Json.parseToJsonElement(contractFixtureJson("sync-indicator.json")).jsonObject }

    @Test
    fun `the window and the copy match the fixture`() {
        assertEquals(fixture["windowMs"]!!.jsonPrimitive.long, SYNC_INDICATOR_WINDOW_MS)
        val copy = fixture["copy"]!!.jsonObject
        assertEquals(copy["retry"]!!.jsonPrimitive.content, SYNC_RETRY_LABEL)
        assertEquals(copy["retrying"]!!.jsonPrimitive.content, SYNC_RETRYING_LABEL)
    }

    @Test
    fun `every case replays`() {
        for (entry in fixture["cases"]!!.jsonArray) {
            val case = entry.jsonObject
            val name = case["name"]!!.jsonPrimitive.content
            val input = case["input"]!!.jsonObject
            val since = input["sinceMs"]!!.takeUnless { it is JsonNull }?.jsonPrimitive?.long
            val got = syncIndicator(
                offline = input["health"]!!.jsonPrimitive.content == "offline",
                inFlight = input["inFlight"]!!.jsonPrimitive.boolean,
                sinceMs = since,
            )
            val expected = case["expected"]!!.jsonObject
            assertEquals(name, expected["spinning"]!!.jsonPrimitive.boolean, got.spinning)
            assertEquals(name, expected["retryLabel"]!!.jsonPrimitive.content, got.retryLabel)
        }
    }
}
