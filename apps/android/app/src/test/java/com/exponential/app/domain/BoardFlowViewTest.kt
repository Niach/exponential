package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test

/** #EXP-2583: [BoardFlowView] builds web's tree node for node (board-flow.json `viewCases`). */
class BoardFlowViewTest {

    private val fixture: JsonObject by lazy { Json.parseToJsonElement(contractFixtureJson("board-flow.json")).jsonObject }

    private fun normalize(e: JsonElement): JsonElement = when (e) {
        is JsonObject -> JsonObject(e.mapValues { normalize(it.value) })
        is JsonArray -> JsonArray(e.map(::normalize))
        is JsonPrimitive -> if (!e.isString && e !is JsonNull) e.content.toDoubleOrNull()?.let(::JsonPrimitive) ?: e else e
    }

    @Test
    fun `the Flow page tree is web's`() {
        for (case in fixture.getValue("viewCases").jsonArray.map { it.jsonObject }) {
            val flow = case.getValue("flow").jsonArray.map {
                val o = it.jsonObject
                BoardFlowView.Week(
                    o.getValue("weekStart").jsonPrimitive.content,
                    o.getValue("created").jsonPrimitive.int,
                    o.getValue("closed").jsonPrimitive.int,
                    o.getValue("open").jsonPrimitive.int,
                )
            }
            val actual = BoardFlowView.tree(flow, case.getValue("weeks").jsonPrimitive.int, case.getValue("phone").jsonPrimitive.boolean)
            assertEquals(case.getValue("name").jsonPrimitive.content, normalize(case.getValue("tree")), normalize(actual))
        }
    }
}
