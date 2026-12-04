package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

@Serializable
private object CloudEmptyInput

@Serializable
private data class CloudIdInput(val id: String)

/** `cloud.status`'s plan (server-only: `cloud_entitlements`). */
@Serializable
data class CloudEntitlement(val tier: String, val source: String? = null, val endsAt: String? = null)

/** `cloud.status`: the caller's plan and hours (the device itself syncs). */
@Serializable
data class CloudStatus(
    val entitlement: CloudEntitlement? = null,
    val periodEnd: String? = null,
    val activeSeconds: Long = 0,
    val hoursUsedUp: Boolean = false,
)

// #EXP-2363/#EXP-2369 (fixtures/cloud-device.json): the cloud router
// (apps/web/src/lib/trpc/cloud.ts). A refusal is a TrpcException whose
// message is the fixture's `refusals[*].copy`.
@Singleton
class CloudApi @Inject constructor(private val trpc: TrpcClient) {

    suspend fun status(accountId: String): CloudStatus = trpc.query(
        accountId,
        path = "cloud.status",
        input = CloudEmptyInput,
        inputSerializer = CloudEmptyInput.serializer(),
        outputSerializer = CloudStatus.serializer(),
    )

    /** `cloud.create`: no input, the tier is the plan's. */
    suspend fun create(accountId: String) {
        trpc.mutation(
            accountId,
            path = "cloud.create",
            input = CloudEmptyInput,
            inputSerializer = CloudEmptyInput.serializer(),
            outputSerializer = JsonElement.serializer(),
        )
    }

    /** `cloud.suspend|restart|reset|delete` on the cloud_devices row [id]. */
    suspend fun act(accountId: String, action: String, id: String) {
        require(action in ROW_ACTIONS) { "Unknown cloud action $action" }
        trpc.mutationUnit(accountId, path = "cloud.$action", input = CloudIdInput(id), inputSerializer = CloudIdInput.serializer())
    }

    companion object {
        val ROW_ACTIONS = setOf("suspend", "restart", "reset", "delete")
    }
}
