package com.exponential.app.data.db

import androidx.room.ColumnInfo
import androidx.room.Entity
import androidx.room.Index
import androidx.room.PrimaryKey

// #EXP-2430: the synced rows are GENERATED (Entities.generated.kt, from
// packages/domain-contract/fixtures/rows.json + rows-kotlin.json). This file
// keeps their hand-written behaviour (the *Extras interfaces each generated
// class implements), the helpers, and the LOCAL-only tables.
//
// Wire-format inconsistency we have to live with: Electric SQL delivers
// rows in PostgreSQL snake_case, but Drizzle queries return rows with the
// JS-side camelCase property names — and tRPC handlers forward those.
// @JsonNames lets each field accept either name on deserialization.

enum class CommentKind { Regular }

/** EXP-741: an agent posted this comment over MCP (the "via MCP" caption). */
val CommentEntity.isViaMcp: Boolean
    get() = source == com.exponential.app.domain.DomainContract.commentSourceMcp

/** SLOP-4: the widget reporter wrote it (the "reporter" caption, no author row). */
val CommentEntity.isFromReporter: Boolean
    get() = source == com.exponential.app.domain.DomainContract.commentSourceReporter

/** SLOP-4: a member's reply the server emailed to the reporter ("to reporter"). */
val CommentEntity.isToReporter: Boolean
    get() = !isFromReporter &&
        audience == com.exponential.app.domain.DomainContract.commentAudienceReporter

// Comment kinds collapsed to regular-only (contract commentKindValues = ["regular"]);
// tolerant decode maps any legacy value to Regular.
fun commentKindOf(raw: String?): CommentKind = CommentKind.Regular

/** Hand-written behaviour of the generated [AttachmentEntity] (Entities.generated.kt). */
interface AttachmentEntityExtras {
    val posterStorageKey: String?

    /** True when the server holds a poster frame for this media row. */
    val hasPoster: Boolean get() = posterStorageKey != null
}

/** #EXP-1832: the generated [SidebarLayoutEntity] as a domain entry. */
fun SidebarLayoutEntity.toEntry(): com.exponential.app.domain.SidebarFolders.Entry =
    com.exponential.app.domain.SidebarFolders.Entry(id, kind, targetId, parentId, name, sortOrder)

/** Hand-written behaviour of the generated [SessionEntity] (Entities.generated.kt). */
interface SessionEntityExtras {
    val parentId: String?
    val status: String
    val agentId: String?
    val scopeTeamIds: String?

    /** #EXP-1715: [scopeTeamIds] as ids; null (or empty) = every team. */
    val scopeTeamIdList: List<String>? get() = scopeTeamIds?.let(PgUuidArraySerializer::parseText)?.takeIf { it.isNotEmpty() }
    val isRoot: Boolean get() = parentId == null
    /** NEW-2: an agent's conversation session ([SessionKind.sessionKindOf]). */
    val isAgent: Boolean get() = !agentId.isNullOrEmpty()
    val isEnded: Boolean get() = status == com.exponential.app.domain.DomainContract.sessionStatusEnded
}

/** Hand-written behaviour of the generated [AgentDefinitionEntity] (Entities.generated.kt). */
interface AgentDefinitionEntityExtras {
    val defaults: String?
    val role: String?
    val skillIds: String?
    val mcpServerIds: String?
    val voice: String?

    /** #EXP-1847: [voice] parsed (null / malformed = none of its own). */
    val agentVoice: com.exponential.app.domain.AgentVoiceLike
        get() = com.exponential.app.domain.AgentVoiceLike.parse(voice)

    /** #EXP-1661: [skillIds] as ids (null / malformed = none). */
    val skillIdList: List<String> get() = parseJsonStringList(skillIds)

    /** #EXP-1793: [mcpServerIds] as ids (null / malformed = none). */
    val mcpServerIdList: List<String> get() = parseJsonStringList(mcpServerIds)

    /** #EXP-1730: [defaults] parsed (null / malformed = no picks). */
    val runnerDefaults: AgentDefaults get() = AgentDefaults.parse(defaults)

    /** S-3: the member's own Assistant (brand mark, orchestrator + voice). */
    val isAssistant: Boolean get() = role == com.exponential.app.domain.DomainContract.agentRoleAssistant
}

/**
 * #EXP-1730 (db-schema `AgentDefaults`): an agent's runner defaults, the picks
 * every run of it starts with (`agents.defaults` jsonb). Blank strings read as
 * null; a missing or malformed object = no picks.
 */
data class AgentDefaults(
    val deviceId: String? = null,
    val cli: String? = null,
    val account: String? = null,
    val model: String? = null,
) {
    companion object {
        val NONE = AgentDefaults()

        fun parse(raw: String?): AgentDefaults {
            if (raw.isNullOrBlank()) return NONE
            val element = runCatching { kotlinx.serialization.json.Json.parseToJsonElement(raw) }.getOrNull()
            val obj = element as? kotlinx.serialization.json.JsonObject ?: return NONE
            fun text(key: String): String? =
                (obj[key] as? kotlinx.serialization.json.JsonPrimitive)
                    ?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }
            return AgentDefaults(
                deviceId = text("deviceId"),
                cli = text("cli"),
                account = text("account"),
                model = text("model"),
            )
        }
    }
}

// VAPP-235 (O1, app-records.json `outbox`): the OFFLINE OUTBOX, one row per
// app host record write (`records_upsert` / `delete` / `batch`), LOCAL ONLY
// (no shape): [writeId] = the client uuid the replay carries (the server's
// dedupe key), [seq] = enqueue order (FIFO), [writes] = the entry's writes as
// JSON, [state] = `pending` | `acked` ([ackedAt] = when the server took it;
// an acked row keeps overlaying until the shape reflects it).
@Entity(
    tableName = "app_record_outbox",
    indices = [Index("app_id")],
)
data class AppRecordOutboxEntity(
    @PrimaryKey @ColumnInfo(name = "write_id") val writeId: String,
    val seq: Long,
    @ColumnInfo(name = "app_id") val appId: String,
    val call: String,
    val writes: String,
    val at: String,
    val state: String,
    @ColumnInfo(name = "acked_at") val ackedAt: String? = null,
)

// #FEED-237 (message-delivery.json): the LOCAL session outbox (no shape): a
// person's message from the press until its synced row takes its place.
// [state] = `sending` | `failed`; [messageId] = the row the server stored
// (null until `sessions.send` answers); [attachmentIds] = the uploads that
// already landed, comma-joined (a resend after a restart carries them);
// [pendingFiles] (v127) = the picked files not uploaded yet, a JSON list of
// `OutboxFile` {filename, contentType, path} whose bytes sit under the app's
// files dir (`outbox/<clientId>/<n>`), so a restart resumes the uploads.
@Entity(
    tableName = "outbox",
    indices = [Index("session_id")],
)
data class OutboxEntity(
    @PrimaryKey @ColumnInfo(name = "client_id") val clientId: String,
    @ColumnInfo(name = "session_id") val sessionId: String,
    val text: String,
    @ColumnInfo(name = "created_at") val createdAt: String,
    val state: String,
    @ColumnInfo(name = "message_id") val messageId: String? = null,
    @ColumnInfo(name = "attachment_ids") val attachmentIds: String? = null,
    @ColumnInfo(name = "pending_files") val pendingFiles: String? = null,
) {
    val attachmentIdList: List<String> get() = attachmentIds?.split(',')?.filter { it.isNotBlank() }.orEmpty()
}

/** Hand-written behaviour of the generated [MessageEntity] (Entities.generated.kt). */
interface MessageEntityExtras {
    val attachmentIds: String?

    /** #EXP-1682: [attachmentIds] as ids (null / malformed = none). */
    val attachmentIdList: List<String> get() = attachmentIds?.let(PgUuidArraySerializer::parseText).orEmpty()
}

@Entity(tableName = "electric_offsets")
data class ElectricOffsetEntity(
    @PrimaryKey @ColumnInfo(name = "shape") val shape: String,
    val handle: String,
    val offset: String,
    // True once an up-to-date control was seen — only then may polls long-poll
    // with live=true; catch-up polls stay non-live per the Electric protocol.
    @ColumnInfo(name = "is_live") val isLive: Boolean = false,
    // Set when Electric told us to re-snapshot (409/400 or an inline
    // must-refetch) and cleared once the snapshot lands. The rows are NOT wiped
    // when this is set: the next poll requests offset=-1 and prepends the wipe
    // to its own batch, so the swap is one transaction and the UI never blanks.
    @ColumnInfo(name = "needs_refetch") val needsRefetch: Boolean = false,
)

/** Hand-written behaviour of the generated [RepositoryEntity] (Entities.generated.kt). */
interface RepositoryEntityExtras {
    val fullName: String

    /** The row's title: the full name's last segment. */
    val name: String get() = com.exponential.app.domain.SidebarTree.repositoryName(fullName)
}

/** Hand-written behaviour of the generated [DesignSystemEntity] (Entities.generated.kt). */
interface DesignSystemEntityExtras {
    val draft: String?

    val hasDraft: Boolean get() = draft != null && draft != "null"
}

