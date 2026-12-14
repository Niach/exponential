package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray

/**
 * #EXP-2746 (fixtures/phone-runner.json): the calls a phone that runs
 * sessions makes as a DEVICE: `devices.register` / `devices.heartbeat` of
 * its `phone` row, and the device half of the session lifecycle
 * (`sessions.claim`, `consume`, `report`, `reply`). The payloads are built by
 * [com.exponential.app.data.phonerunner.PhoneRunnerPayloads] (pure, tested);
 * every input goes out as a [JsonObject] so a required `null`
 * (`defaultsSyncedAt`) survives the app's `explicitNulls = false`.
 */
@Singleton
class PhoneRunnerApi @Inject constructor(private val trpc: TrpcClient) {

    suspend fun register(accountId: String, input: JsonObject) =
        trpc.mutationUnit(accountId, path = "devices.register", input = input, inputSerializer = JsonObject.serializer())

    suspend fun heartbeat(accountId: String, input: JsonObject) =
        trpc.mutationUnit(accountId, path = "devices.heartbeat", input = input, inputSerializer = JsonObject.serializer())

    /** `sessions.claim`: CONFLICT / NOT_FOUND = the session moved away. */
    suspend fun claim(accountId: String, sessionId: String, deviceId: String) =
        trpc.mutationUnit(
            accountId,
            path = "sessions.claim",
            input = buildJsonObject {
                put("sessionId", sessionId)
                put("deviceId", deviceId)
            },
            inputSerializer = JsonObject.serializer(),
        )

    suspend fun consume(accountId: String, sessionId: String, messageIds: List<String>) {
        if (messageIds.isEmpty()) return
        trpc.mutationUnit(
            accountId,
            path = "sessions.consume",
            input = buildJsonObject {
                put("sessionId", sessionId)
                putJsonArray("messageIds") { messageIds.take(100).forEach { add(kotlinx.serialization.json.JsonPrimitive(it)) } }
            },
            inputSerializer = JsonObject.serializer(),
        )
    }

    suspend fun report(accountId: String, sessionId: String, deviceId: String, status: String, busy: Boolean) =
        trpc.mutationUnit(
            accountId,
            path = "sessions.report",
            input = buildJsonObject {
                put("sessionId", sessionId)
                put("deviceId", deviceId)
                put("status", status)
                put("busy", busy)
            },
            inputSerializer = JsonObject.serializer(),
        )

    /** `sessions.reply` with an already SEALED [body] (SealedWriter.sealReply). */
    suspend fun reply(accountId: String, sessionId: String, body: String) =
        trpc.mutationUnit(
            accountId,
            path = "sessions.reply",
            input = buildJsonObject {
                put("sessionId", sessionId)
                put("body", body)
            },
            inputSerializer = JsonObject.serializer(),
        )
}
