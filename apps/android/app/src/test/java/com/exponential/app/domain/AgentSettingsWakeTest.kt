package com.exponential.app.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #EXP-1859: agent-settings.json `voice.wake` replayed ×4 (TS
 * `agent-settings.test.ts`): every `listenersCases`, `rowCases`,
 * `toggleCases`, `clashCases` and `phraseClashCases` entry, plus the copy.
 */
class AgentSettingsWakeTest {

    private val wake: JsonObject by lazy {
        Json.parseToJsonElement(contractFixtureJson("agent-settings.json")).jsonObject
            .getValue("voice").jsonObject.getValue("wake").jsonObject
    }

    private fun JsonObject.str(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private val agents: List<AgentWake.AgentLike> by lazy {
        wake.getValue("agents").jsonArray.map { it.jsonObject }.map {
            AgentWake.AgentLike(
                id = it.str("id")!!,
                role = it.str("role"),
                name = it.str("name")!!,
                voice = AgentVoiceLike.of(it.getValue("voice").jsonObject),
            )
        }
    }

    /** The fixture's base `settings` with the case's keys over it. */
    private fun input(case: JsonObject): AgentWake.Input {
        val merged = JsonObject(wake.getValue("settings").jsonObject + case.getValue("settings").jsonObject)
        val settings = AgentWake.SettingsLike(
            voiceDeviceId = merged.str("voiceDeviceId"),
            agentId = merged.str("agentId"),
            wakeWord = merged.getValue("wakeWord").jsonPrimitive.boolean,
            wakeAgentIds = merged.getValue("wakeAgentIds").jsonArray.map { it.jsonPrimitive.content },
            member = MemberVoiceLike(
                language = merged.str("language")!!,
                voiceFile = merged.str("voiceFile")!!,
                voiceTranscript = merged.str("voiceTranscript")!!,
                wakePhrase = merged.str("wakePhrase")!!,
            ),
        )
        return AgentWake.Input(settings, agents)
    }

    private fun nullable(text: String?): JsonElement = text?.let { JsonPrimitive(it) } ?: JsonNull

    private fun cases(key: String): List<JsonObject> =
        wake.getValue(key).jsonArray.map { it.jsonObject }.also { assertTrue(key, it.isNotEmpty()) }

    @Test
    fun `wake copy is the fixture's`() {
        assertEquals(wake.getValue("copy").jsonObject.str("wakeWord"), AgentWake.Copy.WAKE_WORD)
        // The row shares the Assistant's Wake word label.
        assertEquals(Voice.Copy.WAKE_WORD, AgentWake.Copy.WAKE_WORD)
    }

    @Test
    fun `wake listenersCases`() {
        for (case in cases("listenersCases")) {
            val encoded = JsonArray(
                AgentWake.listeners(input(case)).map {
                    buildJsonObject {
                        put("agentId", it.agentId)
                        put("phrase", it.phrase)
                        put("language", it.language)
                    }
                },
            )
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    @Test
    fun `wake rowCases`() {
        for (case in cases("rowCases")) {
            val row = AgentWake.row(input(case), case.str("agentId")!!)
            val encoded = buildJsonObject {
                put("on", row.on)
                put("error", nullable(row.error))
            }
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    @Test
    fun `wake toggleCases`() {
        for (case in cases("toggleCases")) {
            val toggle = AgentWake.toggle(
                input(case),
                case.str("agentId")!!,
                case.getValue("on").jsonPrimitive.boolean,
            )
            val encoded = buildJsonObject {
                put("wakeWord", toggle.wakeWord)
                put("wakeAgentIds", JsonArray(toggle.wakeAgentIds.map { JsonPrimitive(it) }))
                put("error", nullable(toggle.error))
            }
            assertEquals(case.str("name"), case.getValue("expected"), encoded)
        }
    }

    // #EXP-2493: `clashCases`, `phraseClashCases` and the letter folding
    // are the Rust core's (replayed in crates/domain); they reach the app
    // only through the cases above.
}
