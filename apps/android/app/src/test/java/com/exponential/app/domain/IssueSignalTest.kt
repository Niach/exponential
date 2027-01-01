package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Test

/** [IssueSignal] replays `fixtures/issue-signal.json` `chatCases`, comparing
 *  the WHOLE expected value (the TS reference's own test). */
class IssueSignalTest {
    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("issue-signal.json")).jsonObject
    }

    private fun JsonObject.str(key: String) = getValue(key).jsonPrimitive.content

    @Test
    fun replaysChatCases() {
        for (case in fixture.getValue("chatCases").jsonArray.map { it.jsonObject }) {
            val waiting = case.getValue("waiting").jsonArray.map { it.jsonObject }.map { row ->
                IssueSignal.Waiting(row.str("messageId"), NeedsYou.Kind.entries.first { it.wire == row.str("kind") }, row.str("rootId"))
            }
            val got = IssueSignal.issueChatAsk(waiting, case.str("rootId"), case.str("title"))?.let {
                buildJsonObject {
                    put("kind", it.kind.wire)
                    put("label", it.label)
                    put("messageId", it.messageId)
                }
            } ?: JsonNull
            assertEquals(case.str("name"), case.getValue("expected"), got)
        }
    }

    @Test
    fun theCopyIsTheFixtures() {
        val copy = fixture.getValue("copy").jsonObject
        assertEquals(copy.str("question"), IssueSignal.Copy.QUESTION)
        assertEquals(copy.str("plan"), IssueSignal.Copy.PLAN)
        assertEquals(copy.str("separator"), IssueSignal.Copy.SEPARATOR)
    }
}
