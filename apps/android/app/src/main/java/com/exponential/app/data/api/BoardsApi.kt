package com.exponential.app.data.api

import com.exponential.app.data.db.BoardEntity
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put

// Mirrors apps/web/src/lib/trpc/boards.ts `create`. A repository is OPTIONAL on
// every board (EXP-121); when supplied it's either an existing team-registry
// repo (`repositoryId`) or a brand-new repo connected inline by `fullName` (the
// server validates the GitHub-App install and upserts the registry row in the
// same transaction). Modeled after iOS `BoardRepositoryChoice`.

/** The optional backing-repo choice for `boards.create`. */
sealed interface BoardRepositoryChoice {
    /** Target an existing registry repo (same-team, not archived). */
    data class Registry(val repositoryId: String) : BoardRepositoryChoice

    /**
     * Connect a new repo inline by `owner/name`; extra fields seed the registry
     * row. The installation id is resolved server-side — never sent by clients.
     */
    data class Inline(
        val fullName: String,
        val defaultBranch: String? = null,
        val isPrivate: Boolean? = null,
    ) : BoardRepositoryChoice

    fun toJson(): JsonObject = when (this) {
        is Registry -> buildJsonObject { put("repositoryId", repositoryId) }
        is Inline -> buildJsonObject {
            put("fullName", fullName)
            defaultBranch?.let { put("defaultBranch", it) }
            isPrivate?.let { put("private", it) }
        }
    }
}

@Serializable
private data class CreateBoardResult(val board: JsonObject)

/**
 * `boards.create` input, hand-built so the `repository` union encodes exactly
 * as the server's `z.union` expects (registry vs inline shapes differ) and so
 * an absent optional stays ABSENT rather than riding as a null.
 * `defaultBranch` (EXP-712) is only meaningful with a repository — the server
 * drops it otherwise.
 */
internal fun createBoardInput(
    teamId: String,
    name: String,
    prefix: String,
    color: String?,
    icon: String,
    repository: BoardRepositoryChoice?,
    defaultBranch: String?,
): JsonObject = buildJsonObject {
    put("teamId", teamId)
    put("name", name)
    put("prefix", prefix)
    color?.let { put("color", it) }
    put("icon", icon)
    repository?.let { put("repository", it.toJson()) }
    defaultBranch?.takeIf { it.isNotBlank() }?.let { put("defaultBranch", it) }
}

/**
 * `boards.update`'s branch write (EXP-712). The router applies a field only
 * when the key is PRESENT, so "follow the repo again" has to travel as a
 * literal `null` — and the shared Json's `explicitNulls = false` would drop a
 * null property of a `@Serializable` class, turning the clear into a silent
 * no-op (the ActionsWireFormatTest story).
 */
internal fun updateBoardBranchInput(
    boardId: String,
    defaultBranch: String?,
): JsonObject = buildJsonObject {
    put("boardId", boardId)
    put("defaultBranch", defaultBranch?.let(::JsonPrimitive) ?: JsonNull)
}

/** #EXP-2767: `boards.update`'s name, slug and prefix (only the fields set are written). */
@Serializable
data class UpdateBoardInput(
    val boardId: String,
    val name: String? = null,
    val slug: String? = null,
    val prefix: String? = null,
)

/**
 * `boards.create` result: the new board's id (always present) plus the
 * full row when the server response decodes into a [BoardEntity] (the server
 * returns every column via `.returning()`). The entity drives the optimistic
 * local Room upsert (EXP-46); it's null on older/self-hosted servers whose
 * response is missing required fields — callers then just wait for Electric.
 */
data class CreatedBoardResult(val id: String, val entity: BoardEntity?)

/**
 * #NEW-37: an archived or trashed board, as `boards.listArchived` /
 * `boards.listDeleted` return it (owner-only reads: both states are out of
 * every synced shape, EXP-500). Dates are ISO strings (no transformer).
 */
@Serializable
data class PutAwayBoard(
    val id: String,
    val name: String,
    val color: String? = null,
    val icon: String? = null,
    val repositoryId: String? = null,
    val archivedAt: String? = null,
    val purgeAt: String? = null,
)

@Serializable
private data class PutAwayTeamInput(val teamId: String)

@Serializable
private data class PutAwayBoardInput(val boardId: String)

/** #EXP-2583 (board-flow.json): `boards.flow`'s input and answer. */
@Serializable
private data class BoardFlowInput(val boardId: String, val weeks: Int)

@Serializable
data class BoardFlowWeek(val weekStart: String, val created: Int, val closed: Int, val open: Int)

@Serializable
data class BoardFlowResult(val weeks: Int, val flow: List<BoardFlowWeek>)

@Singleton
class BoardsApi @Inject constructor(
    private val trpc: TrpcClient,
    private val json: Json,
) {

    /** #EXP-2583: `boards.flow{boardId, weeks}`: the board's weekly flow (member read). */
    suspend fun flow(accountId: String, boardId: String, weeks: Int): BoardFlowResult =
        trpc.query(
            accountId,
            path = "boards.flow",
            input = BoardFlowInput(boardId, weeks),
            inputSerializer = BoardFlowInput.serializer(),
            outputSerializer = BoardFlowResult.serializer(),
        )

    /**
     * Create a board. The server uppercases `prefix` and defaults `color` to
     * `#6366f1` when omitted. Since the board-type collapse (EXP-121) we send
     * `icon` (curated contract name) instead of the legacy `type`; a
     * `repository` is OPTIONAL on every board. The inline-connect path needs
     * owner/admin (repo management). `defaultBranch` (EXP-712) pins the
     * board's own branch; null follows the repo's default. Returns the new
     * board id plus the full row when decodable (see [CreatedBoardResult]).
     */
    suspend fun create(
        accountId: String,
        teamId: String,
        name: String,
        prefix: String,
        color: String?,
        icon: String,
        repository: BoardRepositoryChoice?,
        defaultBranch: String? = null,
    ): CreatedBoardResult {
        val input: JsonElement =
            createBoardInput(teamId, name, prefix, color, icon, repository, defaultBranch)
        val board = trpc.mutation(
            accountId,
            path = "boards.create",
            input = input,
            inputSerializer = JsonElement.serializer(),
            outputSerializer = CreateBoardResult.serializer(),
        ).board
        val id = (board["id"] as? JsonPrimitive)?.contentOrNull
            ?: throw TrpcException("boards.create returned no board id")
        // Tolerant full-row decode (BoardEntity accepts the tRPC camelCase
        // names via @JsonNames): a server returning fewer fields degrades to
        // id-only instead of failing the already-committed create.
        val entity = runCatching {
            json.decodeFromJsonElement(BoardEntity.serializer(), board)
        }.getOrNull()
        return CreatedBoardResult(id = id, entity = entity)
    }

    /**
     * `boards.update` — the board's own branch (EXP-712). `null` clears the
     * pin, so the board follows its repo's default branch again. Member-level,
     * like every other board field write; the updated row arrives over
     * Electric.
     */
    suspend fun setDefaultBranch(accountId: String, boardId: String, defaultBranch: String?) =
        trpc.mutationUnit(
            accountId,
            path = "boards.update",
            input = updateBoardBranchInput(boardId, defaultBranch),
            inputSerializer = JsonElement.serializer(),
        )

    /**
     * #EXP-2767 (renames.json): `boards.update {boardId, name?, slug?, prefix?}`
     * (owner-only for slug and prefix); a taken slug or prefix = CONFLICT.
     */
    suspend fun update(accountId: String, input: UpdateBoardInput) =
        trpc.mutationUnit(
            accountId,
            path = "boards.update",
            input = input,
            inputSerializer = UpdateBoardInput.serializer(),
        )

    /** `boards.listArchived` (owner-only). */
    suspend fun listArchived(accountId: String, teamId: String): List<PutAwayBoard> =
        trpc.query(
            accountId,
            path = "boards.listArchived",
            input = PutAwayTeamInput(teamId),
            inputSerializer = PutAwayTeamInput.serializer(),
            outputSerializer = ListSerializer(PutAwayBoard.serializer()),
        )

    /** `boards.listDeleted` (owner-only): the 48h trash, each with its `purgeAt`. */
    suspend fun listDeleted(accountId: String, teamId: String): List<PutAwayBoard> =
        trpc.query(
            accountId,
            path = "boards.listDeleted",
            input = PutAwayTeamInput(teamId),
            inputSerializer = PutAwayTeamInput.serializer(),
            outputSerializer = ListSerializer(PutAwayBoard.serializer()),
        )

    /** `boards.archive` (owner-only). */
    suspend fun archive(accountId: String, boardId: String) =
        trpc.mutationUnit(accountId, path = "boards.archive", input = PutAwayBoardInput(boardId), inputSerializer = PutAwayBoardInput.serializer())

    /** `boards.unarchive` (owner-only). */
    suspend fun unarchive(accountId: String, boardId: String) =
        trpc.mutationUnit(accountId, path = "boards.unarchive", input = PutAwayBoardInput(boardId), inputSerializer = PutAwayBoardInput.serializer())

    /** `boards.restore` (owner-only): out of the trash before the purge. */
    suspend fun restore(accountId: String, boardId: String) =
        trpc.mutationUnit(accountId, path = "boards.restore", input = PutAwayBoardInput(boardId), inputSerializer = PutAwayBoardInput.serializer())
}
