package com.exponential.app.domain

import com.exponential.app.data.db.IssueEventEntity
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// #EXP-2270: `links` and `people` of `issue-move.json` (TS `issue-move.test.ts`).
class IssueMoveTest {
    private val fixture: JsonObject = Json.parseToJsonElement(contractFixtureJson("issue-move.json")).jsonObject

    private fun cases(key: String): List<JsonObject> =
        fixture.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    private fun JsonObject.str(key: String): String? = this[key]?.jsonPrimitive?.contentOrNull

    private fun events(rows: JsonArray) = rows.mapIndexed { index, element ->
        val row = element.jsonObject
        IssueEventEntity(
            id = "e$index",
            issueId = row.str("issueId") ?: "i1",
            teamId = row.str("teamId") ?: "t1",
            type = row.str("type") ?: "board_moved",
            payload = row["payload"]?.toString(),
            createdAt = row.str("createdAt")!!,
            updatedAt = row.str("createdAt")!!,
        )
    }

    @Test
    fun linkCases() {
        for (case in cases("links")) {
            val id = IssueMove.movedIssueId(
                case.str("teamSlug")!!, case.str("teamId"), case.str("identifier")!!,
                events(case.getValue("moves").jsonArray),
            )
            assertEquals(case.str("name"), case.str("expected"), id)
        }
    }

    @Test
    fun peopleCases() {
        for (case in cases("people")) {
            val expected = case.getValue("expected").jsonObject.mapValues { it.value.jsonPrimitive.content }
            assertEquals(case.str("name"), expected, IssueMove.movedPeople(events(case.getValue("events").jsonArray)))
        }
    }
}
