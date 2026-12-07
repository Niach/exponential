package com.exponential.app.domain

import com.exponential.app.ui.chats.ChatRowPrLead
import com.exponential.app.ui.chats.chatRowPrLead
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * EXP-1309/1318: ONE quiet word per Chats row: replays `chat-list.json`
 * `wordTextCases` and `leadCases` (TS `session-tree.test.ts`). #EXP-2547:
 * `wordCases`, `stackCases` and `railCases` replay in the core (`domain`),
 * which derives each row's word ([ChatsIndex]).
 */
class ChatRowWordTest {

    private val fixture: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("chat-list.json")).jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.bool(key: String): Boolean = this[key]?.jsonPrimitive?.boolean ?: false

    private fun cases(key: String): List<JsonObject> = fixture.getValue(key).jsonArray.map { it.jsonObject }

    /** #NEW-49 (TS `chatRowWordText`): `wordTextCases`. */
    @Test
    fun `every word text case matches the fixture`() {
        val cases = cases("wordTextCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val word = case.str("word")?.let { key -> SessionTree.ChatRowWord.entries.first { it.wire == key } }
            val wall = case["wall"]?.takeUnless { it is JsonNull }?.jsonObject
            assertEquals(
                case.str("name"),
                case.str("expected"),
                SessionTree.chatRowWordText(word, case.str("waiting"), wall?.str("kind"), wall?.str("device")),
            )
        }
    }

    /** Release train 2026-10-23 (NEW-41): `leadCases`, the row lead's PR glyph. */
    @Test
    fun `every lead case matches the fixture`() {
        val cases = cases("leadCases")
        assertTrue(cases.isNotEmpty())
        for (case in cases) {
            val states = case.getValue("prStates").jsonArray.map { it.jsonPrimitive.content }
            val actual = when (chatRowPrLead(states)) {
                ChatRowPrLead.Open -> "open"
                ChatRowPrLead.Merged -> "merged"
                null -> null
            }
            assertEquals(case.str("name"), case.str("expected"), actual)
        }
    }

}
