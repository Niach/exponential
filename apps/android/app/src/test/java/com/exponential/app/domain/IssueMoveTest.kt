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

    // #EXP-2274: `issues.movePreview` decodes, and the dialog's rows read it
    // in the fixed order (iOS `IssueMoveTests`).
    private val crossTeam = """
        {"issueId":"i1","allowed":false,"refusal":"openPr","message":"Close or merge this issue's open pull requests before moving it to another team",
         "crossTeam":true,"fromIdentifier":"EXP-12","identifier":"OPS-3",
         "status":{"mapped":"builtin","from":{"id":"s1","name":"In Review"},"to":{"id":"s2","name":"In Review"},"anchor":"in_review"},
         "labels":{"kept":[{"fromId":"l1","toId":"l9","name":"Bug"}],"created":[{"name":"Design","color":"#00ff00"}]},
         "assignee":{"userId":"u2","change":"kept"},"agent":{"agentId":"a1","change":"cleared"},
         "droppedSubscribers":[{"userId":"u3","name":"Cleo"}],
         "droppedRelations":[{"id":"r1","type":"blocks","direction":"outgoing","issueId":"i2","identifier":"EXP-2","title":"x"}],
         "clearsDuplicateOf":{"issueId":"i9","identifier":"EXP-9"},"clearedDuplicates":[{"id":"i8"}],
         "blockers":{"sessions":[],"pullRequests":[{"id":"p1"}]}}
    """.trimIndent()

    private val lenient = Json { ignoreUnknownKeys = true }

    @Test
    fun previewListsEveryChange() {
        val preview = lenient.decodeFromString<IssueMovePreview>(crossTeam)
        assertEquals("openPr", preview.refusal)
        val rows = IssueMove.rows(preview, { if (it == "u2") "Ada" else null }, { "Reviewer" })
        assertEquals(listOf("identifier", "status", "labels", "assignee", "agent", "subscribers", "relations"), rows.map { it.id })
        assertEquals(
            listOf("EXP-12 → OPS-3", "In Review", "Bug, Design (new)", "Ada", "Reviewer → Unassigned", "1 dropped", "3 dropped"),
            rows.map { it.value },
        )
    }

    @Test
    fun missingTargetStatusFallsBackToTheAnchor() {
        val preview = lenient.decodeFromString<IssueMovePreview>(
            crossTeam
                .replace(""""to":{"id":"s2","name":"In Review"}""", """"to":null""")
                .replace(""""from":{"id":"s1","name":"In Review"}""", """"from":{"id":"s1","name":"QA"}"""),
        )
        assertEquals("QA → In Review", IssueMove.rows(preview).first { it.id == "status" }.value)
    }

    @Test
    fun quietRowsAreLeftOut() {
        val preview = lenient.decodeFromString<IssueMovePreview>(
            """
            {"allowed":true,"refusal":null,"message":null,"crossTeam":true,"fromIdentifier":"EXP-1","identifier":"OPS-1",
             "status":{"mapped":"builtin","from":null,"to":null,"anchor":"backlog"},"labels":{"kept":[],"created":[]},
             "assignee":{"userId":"u1","change":"cleared"},"agent":{"agentId":null,"change":"none"},
             "droppedSubscribers":[],"droppedRelations":[],"clearsDuplicateOf":null,"clearedDuplicates":[]}
            """.trimIndent(),
        )
        val rows = IssueMove.rows(preview)
        assertEquals(listOf("identifier", "status", "assignee"), rows.map { it.id })
        assertEquals("Cleared", rows.last().value)
        assertEquals("Move to Ops", IssueMove.submit("Ops"))
    }
}
