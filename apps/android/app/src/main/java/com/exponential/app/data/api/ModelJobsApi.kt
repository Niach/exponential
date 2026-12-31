package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.JsonObject

@Serializable
private class ModelJobsEmptyInput

@Serializable
private data class ModelJobsUpdateInput(val jobs: JsonObject)

@Serializable
private data class StoredModelJobsDto(val jobs: JsonObject)

/** #AOS-4 (model-jobs.json STORAGE): the person's ONE model per job. */
@Singleton
class ModelJobsApi @Inject constructor(private val trpc: TrpcClient) {

    /** The stored picks; none yet = empty. */
    suspend fun get(accountId: String): JsonObject =
        trpc.query(
            accountId,
            path = "modelJobs.get",
            input = ModelJobsEmptyInput(),
            inputSerializer = ModelJobsEmptyInput.serializer(),
            outputSerializer = StoredModelJobsDto.serializer().nullable,
        )?.jobs ?: JsonObject(emptyMap())

    /** One job's new pick; the others stay. */
    suspend fun update(accountId: String, job: String, pick: JsonObject) {
        trpc.mutationUnit(
            accountId,
            path = "modelJobs.update",
            input = ModelJobsUpdateInput(JsonObject(mapOf(job to pick))),
            inputSerializer = ModelJobsUpdateInput.serializer(),
        )
    }
}
