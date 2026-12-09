package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2628: Status, Priority and Estimate as THE genUI Select, replayed off
// `issue-property-select.json` (TS `issue-property-select.test.ts`, same cases).
class IssuePropertySelectTest {
    private val fixture: JsonObject = Json.parseToJsonElement(contractFixtureJson("issue-property-select.json")).jsonObject

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    @Test
    fun `statusCases match the fixture`() {
        for (case in cases("statusCases")) {
            val input = case.getValue("input").jsonObject
            val statuses = input.getValue("statuses").jsonArray.map {
                val s = it.jsonObject
                IssuePropertySelect.Status(s.str("id")!!, s.str("name")!!, s.str("icon")!!, s.str("color"), s.str("builtinKey"))
            }
            val got = IssuePropertySelect.statusProps(
                statuses, input.str("value"), none = input["none"]?.jsonPrimitive?.boolean ?: false, title = input.str("title"),
            )
            assertEquals(case.str("name"), case.getValue("expected"), got)
        }
    }

    @Test
    fun `priorityCases match the fixture`() {
        for (case in cases("priorityCases")) {
            val input = case.getValue("input").jsonObject
            assertEquals(case.str("name"), case.getValue("expected"), IssuePropertySelect.priorityProps(input.str("value"), input.str("title")))
        }
    }

    @Test
    fun `estimateCases match the fixture`() {
        for (case in cases("estimateCases")) {
            val input = case.getValue("input").jsonObject
            val value = input["value"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.int
            assertEquals(case.str("name"), case.getValue("expected"), IssuePropertySelect.estimateProps(input.str("scale")!!, value, input.str("title")))
        }
    }

    @Test
    fun `estimateChangeCases match the fixture`() {
        for (case in cases("estimateChangeCases")) {
            val expected = case["expected"]?.takeUnless { it is JsonNull }?.jsonPrimitive?.int
            assertEquals(case.str("value"), expected, IssuePropertySelect.estimateChange(case.str("value")!!))
        }
    }
}
