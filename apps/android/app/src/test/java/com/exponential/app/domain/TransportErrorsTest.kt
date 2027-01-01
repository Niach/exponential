package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** #EXP-2937: [TransportErrors] replays packages/domain-contract/fixtures/transport-errors.json. */
class TransportErrorsTest {
    private val fixture = Json.parseToJsonElement(contractFixtureJson("transport-errors.json")).jsonObject
    private val outbox = fixture["outbox"]!!.jsonObject

    private fun cases(key: String): List<JsonObject> =
        fixture[key]!!.jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    private fun JsonObject.str(key: String) = this[key]!!.takeIf { it !is JsonNull }?.jsonPrimitive?.content

    @Test
    fun theCopyAndTheOutboxRulesAreTheFixtures() {
        for (kind in TransportErrors.Kind.entries) {
            val key = kind.name.lowercase()
            assertEquals(fixture["copy"]!!.jsonObject.str(key), kind.copy)
            assertEquals(outbox["kept"]!!.jsonObject.str(key), kind.kept)
        }
        assertEquals(outbox.str("keptTitle"), TransportErrors.KEPT_TITLE)
        assertEquals(outbox["retrySeconds"]!!.jsonArray.map { it.jsonPrimitive.int }, TransportErrors.RETRY_SECONDS)
        assertEquals(outbox["keepStatuses"]!!.jsonArray.map { it.jsonPrimitive.int }.toSet(), TransportErrors.KEEP_STATUSES)
    }

    @Test
    fun kinds() {
        for (case in cases("kindCases")) {
            val failure = TransportErrors.Failure.entries.single { it.name.lowercase() == case.str("failure") }
            assertEquals("$case", case.str("kind"), TransportErrors.kind(failure, case["online"]!!.jsonPrimitive.boolean).name.lowercase())
        }
    }

    @Test
    fun outcomes() {
        for (case in cases("outcomeCases")) {
            val outcome = TransportErrors.outcome(case["status"]!!.jsonPrimitive.intOrNull, case.str("code"), case["retry"]!!.jsonPrimitive.boolean)
            assertEquals(case.str("name"), case.str("outcome"), outcome.name.lowercase())
        }
    }
}
