package com.exponential.app.data.sealed

import at.exponential.ui.json.JsonValue
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.TrpcException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
 * `exponential_sessions_send` into a keyed tree leaves sealed (the real
 * sealed-content primitives through exponential-net-ffi), its other args
 * untouched; no key = the call is never made.
 */
class SealedAppActionTest {
    private val key = SealedFfi.generateTreeKey()

    private fun args(vararg pairs: Pair<String, JsonValue>) = linkedMapOf(*pairs)

    private fun ok(sessionId: String): JsonValue =
        JsonValue.parse("""{"content":[{"type":"text","text":"{\"sessionId\":\"$sessionId\",\"messageId\":\"m1\"}"}]}""")

    /** The composer's sealer over a keyed tree at epoch 3. */
    private fun keyedTree(sent: MutableList<String> = mutableListOf(), freshes: MutableList<Boolean> = mutableListOf()): suspend (SessionsSendInput, Boolean) -> PreparedSend =
        { input, fresh ->
            freshes.add(fresh)
            PreparedSend(input.copy(text = SealedFfi.sealBody(key.publicKey, 3, input.text!!), mentionUserIds = listOf("u2"))) { sent.add(it.sessionId) }
        }

    @Test
    fun `a keyed tree gets the sealed text, every other arg untouched`() = runBlocking {
        val calls = mutableListOf<Map<String, JsonValue>>()
        val sent = mutableListOf<String>()
        val given = args(
            "sessionId" to JsonValue.Str("s1"),
            "text" to JsonValue.Str("[Wohnung Watch] stop"),
            "wakeOn" to JsonValue.Arr(listOf(JsonValue.Str("pr:1"))),
        )
        val result = sealedActionCall("exponential_sessions_send", given, keyedTree(sent)) { calls.add(it); ok("s1") }
        assertEquals(ok("s1"), result)
        assertEquals(1, calls.size)
        val text = calls[0]["text"]!!.string!!
        assertNotEquals("[Wohnung Watch] stop", text)
        assertEquals("[Wohnung Watch] stop", SealedFfi.openBody(text, mapOf(3 to key.secret)).text)
        assertEquals(JsonValue.Str("s1"), calls[0]["sessionId"])
        assertEquals(given["wakeOn"], calls[0]["wakeOn"])
        assertEquals(JsonValue.Arr(listOf(JsonValue.Str("u2"))), calls[0]["mentionUserIds"])
        assertEquals(setOf("sessionId", "text", "wakeOn", "mentionUserIds"), calls[0].keys)
        // The sealer's completion runs with the result's sessionId.
        assertEquals(listOf("s1"), sent)
    }

    @Test
    fun `no key: the refusal, the call never made`() = runBlocking {
        var calls = 0
        try {
            sealedActionCall(
                "exponential_sessions_send",
                args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")),
                { _, _ -> throw TrpcException(NO_KEY_REFUSAL) },
            ) { calls++; ok("s1") }
            fail("sent")
        } catch (err: TrpcException) {
            assertEquals(NO_KEY_REFUSAL, err.message)
        }
        assertEquals(0, calls)
    }

    @Test
    fun `a stale tree refused as a result is re-sealed once`() = runBlocking {
        val freshes = mutableListOf<Boolean>()
        var calls = 0
        val refused = JsonValue.parse("""{"isError":true,"content":[{"type":"text","text":"$STALE_TREE_REFUSAL"}]}""")
        val result = sealedActionCall(
            "exponential_sessions_send",
            args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")),
            keyedTree(freshes = freshes),
        ) { if (calls++ == 0) refused else ok("s1") }
        assertEquals(ok("s1"), result)
        assertEquals(listOf(false, true), freshes)
    }

    @Test
    fun `another refusal throws its sentence`() = runBlocking {
        val refused = JsonValue.parse("""{"isError":true,"content":[{"type":"text","text":"Nope"}]}""")
        try {
            sealedActionCall("exponential_sessions_send", args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")), keyedTree()) { refused }
            fail("passed")
        } catch (err: TrpcException) {
            assertEquals("Nope", err.message)
        }
    }

    @Test
    fun `a result's sessionId`() {
        assertEquals("s9", resultSessionId(ok("s9")))
        assertEquals("", resultSessionId(JsonValue.parse("""{"content":[{"type":"text","text":"a sentence"}]}""")))
        assertTrue(resultSessionId(null).isEmpty())
    }
}
