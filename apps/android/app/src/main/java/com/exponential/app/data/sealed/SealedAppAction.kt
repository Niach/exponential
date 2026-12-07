package com.exponential.app.data.sealed

import at.exponential.ui.json.JsonValue
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.SessionsSendResult
import com.exponential.app.data.api.TrpcException
import com.exponential.app.domain.AppActions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

private val actionJson = Json { ignoreUnknownKeys = true; explicitNulls = false; isLenient = true; coerceInputValues = true }

/**
 * #VAPP-342 (app-actions.json `sealedWrites`, the web's `sendSealedAction`):
 * an app's typed `exponential_sessions_send` sealed like the composer's send
 * and card answer, then run as its tools/call ([call]: the via-app claim and
 * all). The `answer` FIRST ([sealActionAnswer]), then the text: [prepare] =
 * [SealedWriter.prepareSend] and the sealer's keys
 * ([AppActions.sealedCallArgs]). No key = [prepare]'s [NO_KEY_REFUSAL] and
 * the call is never made; a `text` or `name` the sealer left in clear outside
 * a `clear_tree` root refuses the same (never plaintext). A refused result
 * (`isError`) throws its sentence so a tree that moved on is re-sealed once
 * ([StaleTree.sendOnce]); the result's `sessionId` keeps a key the send made.
 */
internal suspend fun sealedActionCall(
    name: String,
    args: Map<String, JsonValue>,
    answers: ActionAnswers,
    prepare: suspend (input: SessionsSendInput, fresh: Boolean) -> PreparedSend,
    call: suspend (args: Map<String, JsonValue>) -> Any?,
): Any? {
    val answered = sealActionAnswer(args, answers)
    return StaleTree.sendOnce { fresh ->
        val input = actionJson.decodeFromString(SessionsSendInput.serializer(), JsonValue.Obj(answered).json)
        val prepared = prepare(input, fresh)
        if (!leavesSealed(input, prepared)) throw TrpcException(NO_KEY_REFUSAL)
        val sealed = JsonValue.parse(actionJson.encodeToString(SessionsSendInput.serializer(), prepared.input)).obj.orEmpty()
        val result = call(AppActions.sealedCallArgs(answered, sealed))
        AppActions.actionFailure(name, args, result as? JsonValue)?.let { throw TrpcException(it.description) }
        val sessionId = resultSessionId(result as? JsonValue)
        // EXP-1522: a new tree's key is kept off the caller's (main) thread.
        if (sessionId.isNotEmpty()) withContext(Dispatchers.IO) { prepared.onSent(SessionsSendResult(sessionId = sessionId)) }
        result
    }
}

/** #VAPP-342: nothing the call carries leaves in clear, but into a `clear_tree` root. */
internal fun leavesSealed(input: SessionsSendInput, prepared: PreparedSend): Boolean {
    if (prepared.clear) return true
    val out = prepared.input
    if (!out.name.isNullOrEmpty()) return false
    return input.text.isNullOrEmpty() || SealedContent.isSealedBody(out.text)
}

/** #VAPP-342: the card an app's `answer` answers ([id], its tree's [rootId]); [card] as stored (sealed or not). */
internal class ActionCard(val id: String, val card: JsonObject?, val rootId: String)

/**
 * #VAPP-342: how [sealActionAnswer] reads and seals. [read] = the tools/call
 * `exponential_sessions {op: "get", id, messages: 100}` over the app's MCP;
 * [keyed] = a tree (a root or a session id) has a key
 * ([SealedWriter.treeKeyed]); [seal] = the composer's card-answer sealer
 * ([SealedWriter.prepareCardAnswer]).
 */
internal class ActionAnswers(
    val read: suspend (sessionId: String) -> JsonValue?,
    val keyed: suspend (id: String) -> Boolean,
    val seal: suspend (rootId: String, card: JsonObject, input: AnswerInput) -> AnswerInput,
)

/**
 * #VAPP-342 (`sealedWrites` ANSWER, the web's `sealActionAnswer`): the call
 * with its `answer` to a SEALED card re-sealed inside the card
 * ([AppActions.sealedAnswerArg]); a plaintext card's answer as given. A card
 * this install cannot open, or none found in a keyed tree, throws
 * [LOCKED_ANSWER]: nothing leaves in clear.
 */
internal suspend fun sealActionAnswer(args: Map<String, JsonValue>, answers: ActionAnswers): Map<String, JsonValue> {
    if (!AppActions.answerSeals(args)) return args
    val answer = args["answer"]?.obj ?: return args
    val sessionId = args["sessionId"]?.string ?: return args
    val tree = answers.read(sessionId)
    val found = cardInTree(tree, sessionId, answer["messageId"]?.string)
    if (found == null) {
        if (answers.keyed(treeRootId(tree) ?: sessionId)) throw TrpcException(LOCKED_ANSWER)
        return args
    }
    val card = found.card
    if (card == null || !SealedContent.isSealedCard(card)) return args
    val input = actionJson.decodeFromString(AnswerInput.serializer(), JsonValue.Obj(answer + ("messageId" to JsonValue.Str(found.id))).json)
    val sealedCard = answers.seal(found.rootId, card, input).sealedCard ?: throw TrpcException(LOCKED_ANSWER)
    return args + ("answer" to JsonValue.Obj(AppActions.sealedAnswerArg(answer, found.id, JsonValue.parse(sealedCard.toString()))))
}

/**
 * #VAPP-342 (the web's `cardInTree`): the card a call answers out of an
 * `exponential_sessions get` result: [messageId], else [sessionId]'s newest
 * unanswered question or plan card (the gateway's `find_card`).
 */
internal fun cardInTree(result: JsonValue?, sessionId: String, messageId: String?): ActionCard? {
    val tree = resultJson(result) ?: return null
    val rootId = tree["root"]?.get("id")?.string ?: return null
    for (m in tree["messages"]?.array.orEmpty().asReversed()) {
        val id = m["id"]?.string ?: continue
        val card = (m["card"] as? JsonValue.Obj)?.let { Json.parseToJsonElement(it.json) as? JsonObject }
        val kind = (card?.get("kind") as? JsonPrimitive)?.contentOrNull
        val answeredAt = m["answeredAt"]
        val pick = if (messageId != null) id == messageId else
            m["sessionId"]?.string == sessionId && (answeredAt == null || answeredAt == JsonValue.Null) && (kind == "question" || kind == "plan")
        if (pick) return ActionCard(id, card, rootId)
    }
    return null
}

/** An `exponential_sessions get` result's root id, else null. */
internal fun treeRootId(result: JsonValue?): String? = resultJson(result)?.get("root")?.get("id")?.string

/** A tools/call result's `sessionId` (its JSON text), else ``. */
internal fun resultSessionId(result: JsonValue?): String = resultJson(result)?.get("sessionId")?.string ?: ""

/** A tools/call result's JSON: its `structuredContent`, else its first text content that parses as an object; else null. */
internal fun resultJson(result: JsonValue?): JsonValue? {
    val obj = result?.obj ?: return null
    obj["structuredContent"]?.takeIf { it.obj != null }?.let { return it }
    for (item in obj["content"]?.array.orEmpty()) {
        val text = item["type"]?.string?.takeIf { it == "text" }?.let { item["text"]?.string } ?: continue
        if (!text.trimStart().startsWith("{")) continue
        runCatching { JsonValue.parse(text) }.getOrNull()?.takeIf { it.obj != null }?.let { return it }
    }
    return null
}
