package com.exponential.app.data.api

import com.exponential.app.data.db.IssueEntity
import com.exponential.app.domain.AgentSettings
import com.exponential.app.domain.IssueMovePreview
import com.exponential.app.domain.IssueSearch
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

@Serializable
data class CreateIssueInput(
    @SerialName("boardId") val boardId: String,
    val title: String,
    // Anchor enum value (`status`) XOR status ROW id (`statusId`) — the server
    // rejects both at once (EXP-314). Pickers send statusId; enum-only
    // conveniences keep sending status.
    val status: String? = null,
    @SerialName("statusId") val statusId: String? = null,
    val priority: String? = null,
    val description: String? = null,
    @SerialName("assigneeId") val assigneeId: String? = null,
    // #EXP-1383: a team AGENT as the assignee (exclusive with assigneeId);
    // omitted when null.
    @SerialName("assigneeAgentId") val assigneeAgentId: String? = null,
    @SerialName("dueDate") val dueDate: String? = null,
    // Team label ids assigned at create (issues.create inserts the
    // issue_labels joins in the same transaction). Null = none.
    @SerialName("labelIds") val labelIds: List<String>? = null,
    // EXP-878: the draft this create came from. The server reparents the
    // draft's attachments to the new issue and deletes the draft row in the
    // same transaction — so on this path the description's images MUST already
    // be `/api/attachments/{id}` URLs owned by that draft (nothing is uploaded
    // after the create). Omitted when null (the shared Json drops nulls).
    @SerialName("draftId") val draftId: String? = null,
    // EXP-760/EXP-1097: file the issue as a SUB-ISSUE of this one — the server
    // writes the `parent` relation in the create's own transaction (the
    // detail's Sub-issues `+`). Omitted when null.
    @SerialName("parentId") val parentId: String? = null,
    // EXP-1291: file the issue INTO this session's chat (the chat page's
    // "New issue") — the server links it to the session's ROOT in the
    // create's own transaction, source `user`. Omitted when null.
    @SerialName("sessionId") val chatId: String? = null,
)

@Serializable
data class UpdateIssueInput(
    val id: String,
    val title: String? = null,
    // Anchor enum value (`status`) XOR status ROW id (`statusId`) — mutually
    // exclusive server-side (EXP-314), and statusId may not ride along with a
    // non-null duplicateOfId.
    val status: String? = null,
    @SerialName("statusId") val statusId: String? = null,
    val priority: String? = null,
    val description: String? = null,
    // NOTE: a null here means "don't touch" — the shared Json omits it. Use
    // setAssignee()/bulkUpdate(clearAssignee=true) to actually UNASSIGN.
    @SerialName("assigneeId") val assigneeId: String? = null,
    @SerialName("dueDate") val dueDate: String? = null,
    // Canonical issue this one duplicates (pairs with status='duplicate').
    // NOTE: the shared Json omits nulls (explicitNulls=false), so clearing the
    // FK goes through setDuplicateOf() which sends an explicit JSON null.
    @SerialName("duplicateOfId") val duplicateOfId: String? = null,
)

@Serializable
data class DeleteIssueInput(val id: String)

/**
 * `issues.move` (EXP-57) and `issues.movePreview`: a move to another board,
 * in its team or (#EXP-2255) across teams. The server renumbers the issue in the target board (EXP-42 → ABC-17) and re-points the
 * denormalized children; the response's extra keys (txId, boardSlug) are
 * ignored by the shared Json.
 */
@Serializable
data class MoveIssueInput(
    val id: String,
    @SerialName("boardId") val boardId: String,
)

@Serializable
data class IssueResult(val issue: IssueEntity)

/** `issues.get` input — a UUID or an identifier like `EXP-42`. */
@Serializable
data class GetIssueInput(val id: String)

/**
 * `issues.get` (EXP-264): the direct read that backs an issue the local
 * Electric cache doesn't have yet — a push tap for a row that hasn't synced.
 * `teamId` is TOP-LEVEL (not on the issue), and carries the scope needed to
 * write the label joins locally.
 */
@Serializable
data class IssueGetResult(
    val issue: IssueEntity,
    @SerialName("labelIds") val labelIds: List<String> = emptyList(),
    @SerialName("teamId") val teamId: String,
)

@Serializable
data class SearchIssuesInput(
    // Exactly one of [teamId] and [teamIds] (#EXP-2278: the `#` menu's pass
    // over every member team); the null one is omitted on the wire.
    @SerialName("teamId") val teamId: String? = null,
    val query: String,
    // Server default 20, max 50. Null omits the field (shared Json has
    // explicitNulls=false) so the server default applies.
    val limit: Int? = null,
    @SerialName("teamIds") val teamIds: List<String>? = null,
)

/** One relevance-ordered hit from the server-side full-text `issues.search`. */
@Serializable
data class SearchIssueHit(
    override val id: String,
    val identifier: String,
    val title: String,
    @SerialName("boardId") val boardId: String,
    val status: String,
    val priority: String,
    // EXP-892: `IssueSearch.mergeServerHits` dedupes hits against the locally
    // ranked rows by id — that is the whole of what it needs from a hit.
) : IssueSearch.Hit

/**
 * #EXP-1797: a trashed issue, as `issues.listDeleted` returns it (the trash is
 * out of every synced shape). Dates are ISO strings (no transformer).
 */
@Serializable
data class DeletedIssue(
    val id: String,
    val identifier: String,
    val title: String,
    val boardId: String,
    val deletedAt: String? = null,
    val deletedBy: String? = null,
    val deletedByAgentId: String? = null,
    val purgeAt: String? = null,
)

@Serializable
private data class DeletedIssuesInput(val teamId: String)

@Singleton
class IssuesApi @Inject constructor(private val trpc: TrpcClient) {

    suspend fun create(accountId: String, input: CreateIssueInput): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.create",
            input = input,
            inputSerializer = CreateIssueInput.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    /**
     * Fetch one issue directly, bypassing sync. Throws NOT_FOUND for an
     * unknown/trashed issue and FORBIDDEN when the caller isn't a member —
     * both surface as a [TrpcException] the caller renders as "not available".
     */
    suspend fun get(accountId: String, idOrIdentifier: String): IssueGetResult =
        trpc.query(
            accountId,
            path = "issues.get",
            input = GetIssueInput(idOrIdentifier),
            inputSerializer = GetIssueInput.serializer(),
            outputSerializer = IssueGetResult.serializer(),
        )

    suspend fun update(accountId: String, input: UpdateIssueInput): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.update",
            input = input,
            inputSerializer = UpdateIssueInput.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    /**
     * Move an issue to another board (EXP-57; #EXP-2255 across teams). The
     * returned entity already carries the new boardId + identifier.
     */
    suspend fun move(accountId: String, issueId: String, boardId: String): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.move",
            input = MoveIssueInput(id = issueId, boardId = boardId),
            inputSerializer = MoveIssueInput.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    /**
     * #EXP-2274 (issue-move.json): what moving the issue to [boardId] would
     * change and, when the server would refuse, why. A query: nothing moves.
     */
    suspend fun movePreview(accountId: String, issueId: String, boardId: String): IssueMovePreview =
        trpc.query(
            accountId,
            path = "issues.movePreview",
            input = MoveIssueInput(id = issueId, boardId = boardId),
            inputSerializer = MoveIssueInput.serializer(),
            outputSerializer = IssueMovePreview.serializer(),
        )

    suspend fun delete(accountId: String, id: String) {
        trpc.mutationUnit(
            accountId,
            path = "issues.delete",
            input = DeleteIssueInput(id),
            inputSerializer = DeleteIssueInput.serializer(),
        )
    }

    /** #EXP-1797: `issues.listDeleted` (any member): the team's issue trash. */
    suspend fun listDeleted(accountId: String, teamId: String): List<DeletedIssue> =
        trpc.query(
            accountId,
            path = "issues.listDeleted",
            input = DeletedIssuesInput(teamId),
            inputSerializer = DeletedIssuesInput.serializer(),
            outputSerializer = ListSerializer(DeletedIssue.serializer()),
        )

    /** #EXP-1797: `issues.restore` (any member): back out of the trash. */
    suspend fun restore(accountId: String, id: String) =
        trpc.mutationUnit(accountId, path = "issues.restore", input = DeleteIssueInput(id), inputSerializer = DeleteIssueInput.serializer())

    /** #EXP-1797: `issues.purge` (owners): Delete forever, from the trash. */
    suspend fun purge(accountId: String, id: String) =
        trpc.mutationUnit(accountId, path = "issues.purge", input = DeleteIssueInput(id), inputSerializer = DeleteIssueInput.serializer())

    /**
     * Server-side full-text search over a team's issues — matches title,
     * description, AND comment text (things the local Room substring filter
     * can't see). Requires membership of [teamId]; results come back
     * relevance-ordered.
     */
    suspend fun search(
        accountId: String,
        teamId: String,
        query: String,
        limit: Int? = null,
    ): List<SearchIssueHit> =
        trpc.query(
            accountId,
            path = "issues.search",
            input = SearchIssuesInput(teamId = teamId, query = query, limit = limit),
            inputSerializer = SearchIssuesInput.serializer(),
            outputSerializer = ListSerializer(SearchIssueHit.serializer()),
        )

    /**
     * #EXP-2278 (issue-ref-menu.json): [search] over several teams at once
     * (`teamIds`, 1..50, each a membership) — the `#` menu's server pass over
     * every member team, one relevance-ordered list.
     */
    suspend fun searchTeams(
        accountId: String,
        teamIds: List<String>,
        query: String,
        limit: Int? = null,
    ): List<SearchIssueHit> =
        trpc.query(
            accountId,
            path = "issues.search",
            input = SearchIssuesInput(teamIds = teamIds.distinct().take(50), query = query, limit = limit),
            inputSerializer = SearchIssuesInput.serializer(),
            outputSerializer = ListSerializer(SearchIssueHit.serializer()),
        )

    /**
     * (Re)assign or UNASSIGN a single issue. Assignment can't go through the
     * plain [update] path: the shared Json omits nulls (explicitNulls=false),
     * so a null `assigneeId` never reaches the wire and the server reads the
     * missing key as "leave the assignee alone" — clearing an assignee was a
     * silent no-op. Same explicit-JSON-null escape hatch as [setDuplicateOf].
     */
    suspend fun setAssignee(accountId: String, issueId: String, assignee: AgentSettings.Assignee): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.update",
            input = assigneeUpdateInput(issueId, assignee),
            inputSerializer = JsonObject.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    /**
     * Set or CLEAR an issue's estimate (EXP-630). Like [setAssignee], not
     * [update]: `issues.update` reads a missing `estimate` as "leave it
     * alone" and the shared Json omits nulls, so clearing must reach the
     * wire as an explicit JSON null.
     */
    /**
     * EXP-630 (found while adding estimates): clearing the due date has to
     * reach the server as an explicit JSON null too — `UpdateIssueInput`
     * rides the shared Json with `explicitNulls=false`, so a null `dueDate`
     * was dropped and the web's `issues.update` read it as "untouched".
     */
    suspend fun setDueDate(accountId: String, issueId: String, dueDate: String?): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.update",
            input = buildJsonObject {
                put("id", issueId)
                if (dueDate != null) put("dueDate", dueDate)
                else put("dueDate", JsonNull)
            },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    suspend fun setEstimate(accountId: String, issueId: String, estimate: Int?): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.update",
            input = buildJsonObject {
                put("id", issueId)
                if (estimate != null) put("estimate", estimate)
                else put("estimate", JsonNull)
            },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue

    /**
     * Bulk property write for the multi-select bar — the same
     * `issues.bulkUpdate` procedure web and desktop use. One server
     * transaction for the whole chunk, and (deliberately) NO per-issue
     * notification fan-out past 25 ids: the old client-side loop of
     * `issues.update` calls bypassed that cap, so a 60-issue sweep pushed 60
     * assignment notifications at one person. Callers chunk at the server's
     * 200-id input cap.
     *
     * The body is hand-built for the same reason [setAssignee] is: unassigning
     * the selection ([clearAssignee]) must reach the server as an explicit
     * JSON null, which the shared Json would otherwise drop.
     */
    suspend fun bulkUpdate(
        accountId: String,
        ids: List<String>,
        status: String? = null,
        statusId: String? = null,
        priority: String? = null,
        assigneeId: String? = null,
        clearAssignee: Boolean = false,
        /** #EXP-1383: a team agent for every id (clears the person). */
        assigneeAgentId: String? = null,
    ) {
        trpc.mutationUnit(
            accountId,
            path = "issues.bulkUpdate",
            input = buildJsonObject {
                // EXP-707: the wire name is `issueIds` (renamed from `ids`).
                put("issueIds", JsonArray(ids.map { JsonPrimitive(it) }))
                if (status != null) put("status", status)
                if (statusId != null) put("statusId", statusId)
                if (priority != null) put("priority", priority)
                // #EXP-1383: an assignee write sends BOTH columns, the
                // cleared one as an explicit null.
                if (assigneeId != null || assigneeAgentId != null || clearAssignee) {
                    val next = AgentSettings.Assignee(assigneeId, assigneeAgentId).write()
                    put("assigneeId", next.userId?.let(::JsonPrimitive) ?: JsonNull)
                    put("assigneeAgentId", next.agentId?.let(::JsonPrimitive) ?: JsonNull)
                }
            },
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * Bulk delete for the multi-select bar (EXP-698 r5) — `issues.bulkDelete`,
     * the same procedure web and the IDE call. The rows leave the client as
     * Electric DELETE messages, so (like the single-issue delete) there is
     * nothing to write locally. Callers chunk at the server's 200-id cap.
     */
    suspend fun bulkDelete(accountId: String, ids: List<String>) {
        trpc.mutationUnit(
            accountId,
            path = "issues.bulkDelete",
            input = buildJsonObject {
                put("issueIds", JsonArray(ids.map { JsonPrimitive(it) }))
            },
            inputSerializer = JsonObject.serializer(),
        )
    }

    /**
     * Mark/unmark an issue as a duplicate of a canonical issue — one atomic
     * `issues.update` mutation (masterplan §5e): marking sets `duplicateOfId`
     * AND flips status to the terminal `duplicate` value; unmarking clears the
     * FK (explicit JSON null — the shared Json would otherwise omit it) and
     * restores status to [restoreStatus].
     */
    suspend fun setDuplicateOf(
        accountId: String,
        issueId: String,
        duplicateOfId: String?,
        restoreStatus: String = "backlog",
    ): IssueEntity =
        trpc.mutation(
            accountId,
            path = "issues.update",
            input = buildJsonObject {
                put("id", issueId)
                if (duplicateOfId != null) {
                    put("duplicateOfId", duplicateOfId)
                    put("status", "duplicate")
                } else {
                    put("duplicateOfId", JsonNull)
                    put("status", restoreStatus)
                }
            },
            inputSerializer = JsonObject.serializer(),
            outputSerializer = IssueResult.serializer(),
        ).issue
}

/**
 * #EXP-1383: `issues.update`'s assignee body: BOTH exclusive columns, the
 * cleared one as an explicit JSON null (the shared Json would drop a null
 * property), so picking an agent unassigns the person and vice versa.
 */
internal fun assigneeUpdateInput(issueId: String, assignee: AgentSettings.Assignee): JsonObject {
    val next = assignee.write()
    return buildJsonObject {
        put("id", issueId)
        put("assigneeId", next.userId?.let(::JsonPrimitive) ?: JsonNull)
        put("assigneeAgentId", next.agentId?.let(::JsonPrimitive) ?: JsonNull)
    }
}
