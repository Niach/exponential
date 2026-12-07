package com.exponential.app.data.sealed

import at.exponential.ui.json.JsonValue
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.SessionsSendResult
import com.exponential.app.data.api.TrpcException
import com.exponential.app.domain.AppActions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json

private val actionJson = Json { ignoreUnknownKeys = true; explicitNulls = false; isLenient = true; coerceInputValues = true }

/**
 * #VAPP-342 (app-actions.json `sealedWrites`, the web's `sendSealedAction`):
 * an app's typed `exponential_sessions_send` sealed like the composer's send
 * ([prepare] = [SealedWriter.prepareSend]), then run as its tools/call
 * ([call]: the via-app claim and all) with the call's args and the sealer's
 * keys ([AppActions.sealedCallArgs]). No key = [prepare]'s [NO_KEY_REFUSAL]
 * and the call is never made (never plaintext); a refused result (`isError`)
 * throws its sentence so a tree that moved on is re-sealed once
 * ([StaleTree.sendOnce]); the result's `sessionId` keeps a key the send made.
 */
internal suspend fun sealedActionCall(
    name: String,
    args: Map<String, JsonValue>,
    prepare: suspend (input: SessionsSendInput, fresh: Boolean) -> PreparedSend,
    call: suspend (args: Map<String, JsonValue>) -> Any?,
): Any? = StaleTree.sendOnce { fresh ->
    val input = actionJson.decodeFromString(SessionsSendInput.serializer(), JsonValue.Obj(args).json)
    val prepared = prepare(input, fresh)
    if (!CardItemWire.leavesSealed(prepared.input)) throw TrpcException(NO_KEY_REFUSAL)
    val sealed = JsonValue.parse(actionJson.encodeToString(SessionsSendInput.serializer(), prepared.input)).obj.orEmpty()
    val result = call(AppActions.sealedCallArgs(args, sealed))
    AppActions.actionFailure(name, args, result as? JsonValue)?.let { throw TrpcException(it.description) }
    val sessionId = resultSessionId(result as? JsonValue)
    // EXP-1522: a new tree's key is kept off the caller's (main) thread.
    if (sessionId.isNotEmpty()) withContext(Dispatchers.IO) { prepared.onSent(SessionsSendResult(sessionId = sessionId)) }
    result
}

/** A tools/call result's `sessionId` (its JSON text), else ``. */
internal fun resultSessionId(result: JsonValue?): String {
    for (item in result?.get("content")?.array.orEmpty()) {
        val text = item["text"]?.string ?: continue
        val id = runCatching { JsonValue.parse(text)["sessionId"]?.string }.getOrNull()
        if (id != null) return id
    }
    return ""
}
