package com.exponential.app.data.sealed

import at.exponential.ui.json.JsonValue
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.TrpcException
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/**
 * #VAPP-342 (app-actions.json `sealedWrites`): an app's typed
 * `exponential_sessions_send` into a keyed tree leaves sealed (the real
 * sealed-content primitives through exponential-net-ffi), its other args
 * untouched; no key = the call is never made.
 */
class SealedAppActionTest {
    private val key = SealedFfi.generateTreeKey()

    private fun args(vararg pairs: Pair<String, JsonValue>) = linkedMapOf(*pairs)

    /** No answer in the call: nothing is read. */
    private val noCards = ActionAnswers(read = { error("read") }, keyed = { error("keyed") }, seal = { _, _, _ -> error("seal") })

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
        val result = sealedActionCall("exponential_sessions_send", given, noCards, keyedTree(sent)) { calls.add(it); ok("s1") }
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
    fun `no key = the refusal, the call never made`() = runBlocking {
        var calls = 0
        try {
            sealedActionCall(
                "exponential_sessions_send",
                args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")),
                noCards,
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
            noCards,
            keyedTree(freshes = freshes),
        ) { if (calls++ == 0) refused else ok("s1") }
        assertEquals(ok("s1"), result)
        assertEquals(listOf(false, true), freshes)
    }

    @Test
    fun `another refusal throws its sentence`() = runBlocking {
        val refused = JsonValue.parse("""{"isError":true,"content":[{"type":"text","text":"Nope"}]}""")
        try {
            sealedActionCall("exponential_sessions_send", args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")), noCards, keyedTree()) { refused }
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

    // #VAPP-342 (`sealedWrites` ANSWER): the answer is sealed first, inside its card.

    private val sealedPlan = """{"kind":"plan","sealed":"exp-sealed:v1:2:EEEE"}"""

    /** An `exponential_sessions get` result of root r1 over [messages]. */
    private fun tree(vararg messages: String): JsonValue {
        val inner = """{"root":{"id":"r1"},"messages":[${messages.joinToString(",")}]}"""
        return JsonValue.Obj(mapOf("content" to JsonValue.Arr(listOf(JsonValue.Obj(mapOf("type" to JsonValue.Str("text"), "text" to JsonValue.Str(inner)))))))
    }

    private fun message(id: String, card: String?, sessionId: String = "s1", answeredAt: String? = null) =
        """{"id":"$id","sessionId":"$sessionId","card":${card ?: "null"},"answeredAt":${answeredAt?.let { "\"$it\"" } ?: "null"}}"""

    private val plainPrepare: suspend (SessionsSendInput, Boolean) -> PreparedSend = { input, _ -> PreparedSend(input) }

    @Test
    fun `an answer to a sealed card leaves re-sealed inside it, nothing else in clear`() = runBlocking {
        val calls = mutableListOf<Map<String, JsonValue>>()
        val sealedWith = mutableListOf<Triple<String, String, AnswerInput>>()
        val answers = ActionAnswers(
            read = { id -> assertEquals("s1", id); tree(message("m1", sealedPlan), message("m2", """{"kind":"replies"}""")) },
            keyed = { true },
            seal = { rootId, card, input ->
                sealedWith.add(Triple(rootId, card.toString(), input))
                input.copy(sealedCard = Json.parseToJsonElement("""{"kind":"plan","sealed":"exp-sealed:v1:2:NEW"}""") as JsonObject, feedback = null)
            },
        )
        val given = args(
            "sessionId" to JsonValue.Str("s1"),
            "answer" to JsonValue.parse("""{"decision":"approved","fresh":true,"feedback":"ok"}"""),
        )
        sealedActionCall("exponential_sessions_send", given, answers, plainPrepare) { calls.add(it); ok("s1") }
        assertEquals(1, calls.size)
        assertEquals(
            """{"decision":"approved","fresh":true,"messageId":"m1","sealedCard":{"kind":"plan","sealed":"exp-sealed:v1:2:NEW"}}""",
            calls[0]["answer"]!!.json,
        )
        assertEquals(setOf("sessionId", "answer"), calls[0].keys)
        val (rootId, card, input) = sealedWith.single()
        assertEquals("r1", rootId)
        assertEquals(sealedPlan, card)
        assertEquals("m1", input.messageId)
        assertEquals("ok", input.feedback)
    }

    @Test
    fun `the answer first, then the text`() = runBlocking {
        val order = mutableListOf<String>()
        val answers = ActionAnswers(
            read = { order.add("read"); tree(message("m1", sealedPlan)) },
            keyed = { true },
            seal = { _, card, input -> order.add("seal"); input.copy(sealedCard = card) },
        )
        val calls = mutableListOf<Map<String, JsonValue>>()
        val given = args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("yes"), "answer" to JsonValue.parse("""{"decision":"approved"}"""))
        sealedActionCall("exponential_sessions_send", given, answers, { input, fresh -> order.add("text"); keyedTree()(input, fresh) }) { calls.add(it); ok("s1") }
        assertEquals(listOf("read", "seal", "text"), order)
        assertTrue(SealedContent.isSealedBody(calls.single()["text"]!!.string))
        assertEquals(JsonValue.Str("m1"), calls.single()["answer"]!!["messageId"])
    }

    @Test
    fun `a plaintext card takes the answer as given`() = runBlocking {
        val calls = mutableListOf<Map<String, JsonValue>>()
        val answers = ActionAnswers(read = { tree(message("m1", """{"kind":"question","questions":[]}""")) }, keyed = { false }, seal = { _, _, _ -> error("sealed") })
        val given = args("sessionId" to JsonValue.Str("s1"), "answer" to JsonValue.parse("""{"answers":["Yes"]}"""))
        sealedActionCall("exponential_sessions_send", given, answers, plainPrepare) { calls.add(it); ok("s1") }
        assertEquals(given, calls.single())
    }

    @Test
    fun `a sealed card this install cannot open fails, nothing sent`() = runBlocking {
        var calls = 0
        val answers = ActionAnswers(read = { tree(message("m1", sealedPlan)) }, keyed = { true }, seal = { _, _, _ -> throw TrpcException(LOCKED_ANSWER) })
        try {
            sealedActionCall("exponential_sessions_send", args("sessionId" to JsonValue.Str("s1"), "answer" to JsonValue.parse("""{"decision":"approved"}""")), answers, plainPrepare) { calls++; ok("s1") }
            fail("sent")
        } catch (err: TrpcException) {
            assertEquals(LOCKED_ANSWER, err.message)
        }
        assertEquals(0, calls)
    }

    @Test
    fun `no card in a keyed tree fails, nothing sent, in a clear tree the answer goes as given`() = runBlocking {
        val keyedIds = mutableListOf<String>()
        var calls = 0
        val given = args("sessionId" to JsonValue.Str("s1"), "answer" to JsonValue.parse("""{"answers":["Yes"]}"""))
        val keyed = ActionAnswers(read = { tree() }, keyed = { keyedIds.add(it); true }, seal = { _, _, _ -> error("sealed") })
        try {
            sealedActionCall("exponential_sessions_send", given, keyed, plainPrepare) { calls++; ok("s1") }
            fail("sent")
        } catch (err: TrpcException) {
            assertEquals(LOCKED_ANSWER, err.message)
        }
        assertEquals(0, calls)
        assertEquals(listOf("r1"), keyedIds)
        val clear = ActionAnswers(read = { tree() }, keyed = { false }, seal = { _, _, _ -> error("sealed") })
        sealedActionCall("exponential_sessions_send", given, clear, plainPrepare) { calls++; ok("s1") }
        assertEquals(1, calls)
    }

    @Test
    fun `a dismiss is not read`() = runBlocking {
        val given = args("sessionId" to JsonValue.Str("s1"), "answer" to JsonValue.parse("""{"dismissed":true}"""))
        assertEquals(given, sealActionAnswer(given, noCards))
    }

    @Test
    fun `the card = messageId, else the session's newest unanswered question or plan`() {
        val result = tree(
            message("m1", """{"kind":"question"}"""),
            message("m2", sealedPlan),
            message("m3", """{"kind":"plan"}""", answeredAt = "2026-12-07T10:00:00Z"),
            message("m4", """{"kind":"question"}""", sessionId = "s2"),
            message("m5", """{"kind":"replies"}"""),
        )
        assertEquals("m2", cardInTree(result, "s1", null)?.id)
        assertEquals("r1", cardInTree(result, "s1", null)?.rootId)
        assertEquals("m4", cardInTree(result, "s2", null)?.id)
        assertEquals("m1", cardInTree(result, "s1", "m1")?.id)
        assertEquals(null, cardInTree(result, "s1", "nope"))
        assertEquals(null, cardInTree(JsonValue.parse("""{"content":[{"type":"text","text":"Not found"}]}"""), "s1", null))
        assertEquals("r1", treeRootId(result))
    }

    // #VAPP-342: a `name`-only new root never leaves in clear.

    private val newRoot = args("teamId" to JsonValue.Str("t1"), "deviceId" to JsonValue.Str("d1"), "name" to JsonValue.Str("Watch"))

    @Test
    fun `a name-only new root leaves as sealedName`() = runBlocking {
        val calls = mutableListOf<Map<String, JsonValue>>()
        val prepare: suspend (SessionsSendInput, Boolean) -> PreparedSend = { input, _ ->
            PreparedSend(input.copy(name = null, sealedName = SealedFfi.sealBody(key.publicKey, 1, input.name!!)))
        }
        sealedActionCall("exponential_sessions_send", newRoot, noCards, prepare) { calls.add(it); ok("r9") }
        val call = calls.single()
        assertEquals(null, call["name"])
        assertEquals(null, call["text"])
        assertEquals("Watch", SealedFfi.openBody(call["sealedName"]!!.string!!, mapOf(1 to key.secret)).text)
    }

    @Test
    fun `a name the sealer left in clear fails, nothing sent, a clear tree takes it`() = runBlocking {
        var calls = 0
        try {
            sealedActionCall("exponential_sessions_send", newRoot, noCards, plainPrepare) { calls++; ok("r9") }
            fail("sent")
        } catch (err: TrpcException) {
            assertEquals(NO_KEY_REFUSAL, err.message)
        }
        assertEquals(0, calls)
        val sent = mutableListOf<Map<String, JsonValue>>()
        sealedActionCall("exponential_sessions_send", newRoot, noCards, { input, _ -> PreparedSend(input, clear = true) }) { sent.add(it); ok("r9") }
        assertEquals(JsonValue.Str("Watch"), sent.single()["name"])
    }

    @Test
    fun `a text the sealer left in clear fails`() = runBlocking {
        try {
            sealedActionCall("exponential_sessions_send", args("sessionId" to JsonValue.Str("s1"), "text" to JsonValue.Str("go")), noCards, plainPrepare) { fail("sent") }
            fail("sent")
        } catch (err: TrpcException) {
            assertEquals(NO_KEY_REFUSAL, err.message)
        }
    }
}
