package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

// #EXP-2329 (design-system-pages.json): team DESIGN SYSTEMS
// (apps/web/src/lib/trpc/design-systems.ts). The rows sync through the
// `design_systems` shape WITH the draft; a published version's document is
// `designSystems.get {id, version}` on demand. Every member writes (no owner
// rule). The editor chat = `sessions.send {designSystemId}` (SessionsApi).

/** `designSystems.get`'s answer: the version's document, its STAMPED eUI
 *  theme (`stampTheme`) and the version list. [version] null = the draft. */
data class DesignSystemRead(
    val version: Int?,
    val document: JsonObject,
    val theme: JsonObject,
    val versions: List<Int>,
)

/** `designSystems.import`'s answer: the new system and its import warnings. */
data class DesignSystemImported(val id: String, val warnings: Int)

@Serializable
private data class DesignSystemIdInput(val id: String)

@Singleton
class DesignSystemsApi @Inject constructor(private val trpc: TrpcClient) {

    /** A version's document (`null` = the draft) with its stamped theme. */
    suspend fun get(accountId: String, id: String, version: Int?): DesignSystemRead {
        val input = buildJsonObject {
            put("id", id)
            if (version == null) put("version", "draft") else put("version", version)
        }
        val out = trpc.query(accountId, "designSystems.get", input, JsonObject.serializer(), JsonObject.serializer())
        val at = out["version"] as? JsonPrimitive
        return DesignSystemRead(
            version = if (at == null || at.isString) null else at.intOrNull,
            document = out["document"] as? JsonObject ?: JsonObject(emptyMap()),
            theme = out["theme"] as? JsonObject ?: JsonObject(emptyMap()),
            versions = (out["versions"] as? JsonArray).orEmpty().mapNotNull {
                ((it as? JsonObject)?.get("number") as? JsonPrimitive)?.intOrNull
            },
        )
    }

    /** NEW: the server names it (`copy.untitled`, de-duplicated); the new id. */
    suspend fun create(accountId: String, teamId: String): String {
        val out = trpc.mutation(
            accountId,
            "designSystems.create",
            buildJsonObject { put("teamId", teamId) },
            JsonObject.serializer(),
            JsonObject.serializer(),
        )
        return out.systemId() ?: throw TrpcException("designSystems.create answered no id")
    }

    /** SAVE: the edited document (and name / description when changed) against
     *  the saved revision; a stale one = a CONFLICT [TrpcException]. */
    suspend fun update(
        accountId: String,
        id: String,
        expectedRevision: Int,
        document: JsonObject?,
        name: String? = null,
        description: String? = null,
        unlink: List<String> = emptyList(),
    ) {
        val input = buildJsonObject {
            put("id", id)
            put("expectedRevision", expectedRevision)
            if (document != null) put("document", document)
            if (name != null) put("name", name)
            if (description != null) put("description", description)
            if (unlink.isNotEmpty()) put("unlink", JsonArray(unlink.map(::JsonPrimitive)))
        }
        trpc.mutationUnit(accountId, "designSystems.update", input, JsonObject.serializer())
    }

    /** PUBLISH the draft: the new version's number. */
    suspend fun publish(accountId: String, id: String, expectedRevision: Int): Int {
        val out = trpc.mutation(
            accountId,
            "designSystems.publish",
            buildJsonObject {
                put("id", id)
                put("expectedRevision", expectedRevision)
            },
            JsonObject.serializer(),
            JsonObject.serializer(),
        )
        return ((out["version"] as? JsonObject)?.get("number") as? JsonPrimitive)?.intOrNull ?: 0
    }

    /** The TEAM default ([designSystemId] null = clear it). */
    suspend fun setTeamDefault(accountId: String, teamId: String, designSystemId: String?) {
        val input = buildJsonObject {
            put("teamId", teamId)
            put("scope", "team")
            put("designSystemId", designSystemId?.let(::JsonPrimitive) ?: JsonNull)
        }
        trpc.mutationUnit(accountId, "designSystems.setDefault", input, JsonObject.serializer())
    }

    suspend fun delete(accountId: String, id: String) {
        trpc.mutationUnit(accountId, "designSystems.delete", DesignSystemIdInput(id), DesignSystemIdInput.serializer())
    }

    /** IMPORT (`css` | `tailwind` | `app` | `package` | `screenshot`): the
     *  server parses; a NEW system with the imported draft. */
    suspend fun import(
        accountId: String,
        teamId: String,
        kind: String,
        name: String? = null,
        content: String? = null,
        appId: String? = null,
        fileName: String? = null,
    ): DesignSystemImported {
        val input = buildJsonObject {
            put("teamId", teamId)
            put("kind", kind)
            name?.trim()?.takeIf { it.isNotEmpty() }?.let { put("name", it) }
            content?.let { put("content", it) }
            appId?.let { put("appId", it) }
            fileName?.let { put("fileName", it) }
        }
        val out = trpc.mutation(accountId, "designSystems.import", input, JsonObject.serializer(), JsonObject.serializer())
        val id = out.systemId() ?: throw TrpcException("designSystems.import answered no id")
        return DesignSystemImported(id, (out["warnings"] as? JsonArray)?.size ?: 0)
    }

    /** The viewer's editor chat for the system (null = none yet). */
    suspend fun editorSession(accountId: String, id: String): String? {
        val out = trpc.query(accountId, "designSystems.editorSession", DesignSystemIdInput(id), DesignSystemIdInput.serializer(), JsonObject.serializer())
        return (out["sessionId"] as? JsonPrimitive)?.takeIf { it.isString }?.content
    }

    private fun JsonObject.systemId(): String? =
        ((this["designSystem"] as? JsonObject)?.get("id") as? JsonPrimitive)?.takeIf { it.isString }?.content
}

/** A synced draft's JSON as an object (null = none / not an object). */
fun parseDesignSystemDocument(json: String?): JsonObject? =
    json?.let { runCatching { kotlinx.serialization.json.Json.parseToJsonElement(it) as? JsonObject }.getOrNull() }
