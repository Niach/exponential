package com.exponential.app.data.api

import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

// Mirrors apps/web/src/lib/trpc/repositories.ts + boards.ts. Repositories are
// server-only (NOT an Electric shape) — read on demand over tRPC for the
// team-settings registry and the create-board / retarget pickers.
// The GitHub-App install/connect hop runs in-app via a Custom Tab (EXP-45);
// registering a picked repo in the registry is `add` (EXP-225).

/**
 * A board that points at a repo, computed from `boards.repository_id`
 * (masterplan v4 §3.2 — `repositories.list` no longer returns join rows).
 * Powers the settings "used by" chips and the picker "in use" hints.
 */
@Serializable
data class RepoBoardRef(
    val id: String,
    val name: String,
    val slug: String,
)

/**
 * The member who shared this repo with the team (EXP-557 per-user sharing —
 * `sharedBy` on `repositories.list` rows). Null for pre-sharing legacy rows.
 * Row management (remove, default-branch
 * pin) is sharer-or-owner; the row is informational for everyone else.
 */
@Serializable
data class RepoSharedBy(
    val id: String,
    val name: String? = null,
    val email: String? = null,
)

/**
 * One connected repo in the team registry (`repositories.list` row).
 * `private` is a Kotlin keyword so it's mapped via @SerialName.
 */
@Serializable
data class TeamRepo(
    val id: String,
    val fullName: String,
    val defaultBranch: String = "main",
    @SerialName("private") val isPrivate: Boolean = false,
    // v4: the boards backed by this repo (many for a monorepo).
    val boards: List<RepoBoardRef> = emptyList(),
    // EXP-557: who connected the repo (and thereby shared it with the team).
    val sharedBy: RepoSharedBy? = null,
    // EXP-462: GitHub's own default (`defaultBranch` folds in the team pin);
    // picking it in the branch chip clears the pin.
    val githubDefaultBranch: String? = null,
    // #EXP-1616: `github` | `ecode` (Exponential's own git); repo-page.json
    // `copy.provider` names it on every row.
    val provider: String = "github",
    // #EXP-1616: `exp://<team>/<name>` for an ecode repo (its clone URL).
    val remoteUrl: String? = null,
)

/** #EXP-1616 `repositories.settings`: one backup bundle of an ecode repo. */
@Serializable
data class RepoBackup(
    val id: String,
    val createdAt: String,
    val bytes: Long = 0,
    val refs: Int = 0,
)

/** #EXP-1616 `repositories.settings`: the repo page's Settings tab. */
@Serializable
data class RepoSettings(
    val id: String,
    val fullName: String,
    val remoteUrl: String? = null,
    val defaultBranch: String = "main",
    val mirrorUrl: String? = null,
    val mirrorEnabled: Boolean = false,
    val backups: List<RepoBackup> = emptyList(),
    // #EXP-2176: the GitHub sync (repo-page.json SYNC); defaults = off.
    val sync: RepoSync = RepoSync(),
)

/** #EXP-2176 `repositories.settings.sync`: never the token itself. */
@Serializable
data class RepoSync(
    val mode: String = "none",
    val url: String? = null,
    val lastSyncedAt: String? = null,
    val lastError: String? = null,
    val hasToken: Boolean = false,
)

/** #EXP-2176 `create`'s `sync` (mirror | import); null = none. */
data class RepoSyncInput(val mode: String, val url: String, val token: String? = null)

/** #EXP-1616 `repositories.branches`: an ecode branch and its tip. */
@Serializable
data class RepoBranch(val name: String, val sha: String = "")

@Serializable
private data class RepoBranchesResult(val branches: List<RepoBranch> = emptyList())

@Serializable
private data class RestoreInput(val repositoryId: String, val backupId: String)

@Serializable
private data class RepoTeamIdInput(val teamId: String)

@Serializable
private data class RepoHasCodeResult(val hasCode: Boolean = false)

@Serializable
private data class RepositoryIdInput(val repositoryId: String)

@Serializable
private data class AddRepoInput(
    val teamId: String,
    val fullName: String,
    val defaultBranch: String,
    @SerialName("private") val isPrivate: Boolean,
)

@Serializable
private data class BranchesResult(val branches: List<String> = emptyList())

/**
 * `boards.setRepository` input (EXP-712). Hand-built because a retarget must
 * be able to send a literal `null` repositoryId ("No repository"), which the
 * shared Json's `explicitNulls = false` would drop off a `@Serializable`
 * class. `defaultBranch` stays ABSENT unless pinned: the server resets the
 * board's branch on every retarget precisely when the key is missing.
 */
internal fun setBoardRepositoryInput(
    boardId: String,
    repositoryId: String?,
    defaultBranch: String?,
): JsonObject = buildJsonObject {
    put("boardId", boardId)
    put("repositoryId", repositoryId?.let(::JsonPrimitive) ?: JsonNull)
    defaultBranch?.takeIf { it.isNotBlank() }?.let { put("defaultBranch", it) }
}

@Singleton
class RepositoriesApi @Inject constructor(private val trpc: TrpcClient) {

    /** Member-readable: the team's repos with their backing boards. */
    suspend fun list(accountId: String, teamId: String): List<TeamRepo> =
        trpc.query(
            accountId,
            path = "repositories.list",
            input = RepoTeamIdInput(teamId),
            inputSerializer = RepoTeamIdInput.serializer(),
            outputSerializer = ListSerializer(TeamRepo.serializer()),
        )

    /** #EXP-2175 `repositories.hasCode{teamId}`: whether a team repository
     *  holds code (a linked GitHub one, or a hosted one with a ref) — the
     *  getting-started `push` step's one-shot signal. */
    suspend fun hasCode(accountId: String, teamId: String): Boolean =
        trpc.query(
            accountId,
            path = "repositories.hasCode",
            input = RepoTeamIdInput(teamId),
            inputSerializer = RepoTeamIdInput.serializer(),
            outputSerializer = RepoHasCodeResult.serializer(),
        ).hasCode

    /**
     * Member-level since EXP-557 (per-user sharing): register a repo reachable
     * through the caller's OWN GitHub connection (`repositories.add`, web
     * parity — repositories-section.tsx); connecting shares it with the team.
     * The `{repository}` response is discarded; callers re-fetch the registry
     * list.
     */
    suspend fun add(
        accountId: String,
        teamId: String,
        fullName: String,
        defaultBranch: String,
        isPrivate: Boolean,
    ) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.add",
            input = AddRepoInput(teamId, fullName, defaultBranch, isPrivate),
            inputSerializer = AddRepoInput.serializer(),
        )

    /**
     * Sharer-or-owner (server-enforced, EXP-557): remove a repo. #EXP-2171:
     * never refused; the boards defaulting to it keep none.
     */
    suspend fun remove(accountId: String, repositoryId: String) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.remove",
            input = RepositoryIdInput(repositoryId),
            inputSerializer = RepositoryIdInput.serializer(),
        )

    /**
     * Member-level (EXP-557): retarget a board's backing repo (masterplan v4
     * §3.2 — `boards.setRepository`, replacing the deleted
     * link/unlink/setPrimary). `repositoryId = null` detaches the board.
     * EXP-712: a retarget RESETS the board's pinned branch (it belonged to the
     * old repo) unless `defaultBranch` names the new one.
     */
    suspend fun setRepository(
        accountId: String,
        boardId: String,
        repositoryId: String?,
        defaultBranch: String? = null,
    ) =
        trpc.mutationUnit(
            accountId,
            path = "boards.setRepository",
            input = setBoardRepositoryInput(boardId, repositoryId, defaultBranch),
            inputSerializer = JsonElement.serializer(),
        )

    /**
     * Member-gated (EXP-712): the repo's branches, straight from GitHub via
     * the server's installation token — the option list for a board's Branch
     * picker. Throws `BAD_GATEWAY` when GitHub can't be reached.
     */
    /**
     * Sharer-or-owner (EXP-462, web `DefaultBranchMenu`): pin the branch the
     * team treats as this repo's default; null clears the pin (follow
     * GitHub). Hand-built input: the literal `null` must reach the server.
     */
    suspend fun setDefaultBranch(accountId: String, repositoryId: String, branch: String?) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.setDefaultBranch",
            input = buildJsonObject {
                put("repositoryId", repositoryId)
                put("branch", branch?.let(::JsonPrimitive) ?: JsonNull)
            },
            inputSerializer = JsonElement.serializer(),
        )

    suspend fun listBranches(accountId: String, repositoryId: String): List<String> =
        trpc.query(
            accountId,
            path = "repositories.listBranches",
            input = RepositoryIdInput(repositoryId),
            inputSerializer = RepositoryIdInput.serializer(),
            outputSerializer = BranchesResult.serializer(),
        ).branches

    /**
     * #EXP-1616 (owners): create an EMPTY Exponential repo on the team
     * bucket; its first `git push exp://<team>/<name>` fills it. Hand-built
     * input: the literal `null` mirror must reach the server.
     */
    suspend fun create(accountId: String, teamId: String, name: String, defaultBranch: String, mirrorUrl: String?) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.create",
            input = buildJsonObject {
                put("teamId", teamId)
                put("name", name)
                put("defaultBranch", defaultBranch)
                put("mirrorUrl", mirrorUrl?.let(::JsonPrimitive) ?: JsonNull)
            },
            inputSerializer = JsonElement.serializer(),
        )

    /**
     * #EXP-2171 New › Repository (repo-page.json NEW › REPOSITORY): a hosted
     * repository, its id back (the page opens it). [description] optional.
     */
    suspend fun createHosted(
        accountId: String,
        teamId: String,
        name: String,
        description: String?,
        defaultBranch: String,
        mirrorUrl: String?,
        sync: RepoSyncInput? = null,
    ): String {
        val out = trpc.mutation(
            accountId,
            path = "repositories.create",
            input = buildJsonObject {
                put("teamId", teamId)
                put("name", name)
                description?.takeIf { it.isNotBlank() }?.let { put("description", it) }
                put("defaultBranch", defaultBranch)
                put("mirrorUrl", mirrorUrl?.let(::JsonPrimitive) ?: JsonNull)
                sync?.let { s ->
                    put(
                        "sync",
                        buildJsonObject {
                            put("mode", s.mode)
                            put("url", s.url)
                            s.token?.takeIf { it.isNotBlank() }?.let { put("token", it) }
                        },
                    )
                }
            },
            inputSerializer = JsonElement.serializer(),
            outputSerializer = JsonElement.serializer(),
        )
        return ((out as JsonObject)["repository"] as JsonObject)["id"].let { (it as JsonPrimitive).content }
    }

    /** #EXP-1616 (members): an ecode repo's Settings tab. */
    suspend fun settings(accountId: String, repositoryId: String): RepoSettings =
        trpc.query(
            accountId,
            path = "repositories.settings",
            input = RepositoryIdInput(repositoryId),
            inputSerializer = RepositoryIdInput.serializer(),
            outputSerializer = RepoSettings.serializer(),
        )

    /** #EXP-1616 (members): an ecode repo's branches with their tips. */
    suspend fun branches(accountId: String, repositoryId: String): List<RepoBranch> =
        trpc.query(
            accountId,
            path = "repositories.branches",
            input = RepositoryIdInput(repositoryId),
            inputSerializer = RepositoryIdInput.serializer(),
            outputSerializer = RepoBranchesResult.serializer(),
        ).branches

    /** #EXP-1616 (owners): the optional GitHub mirror, pushed after each landing. */
    suspend fun setMirror(accountId: String, repositoryId: String, mirrorUrl: String?, enabled: Boolean) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.setMirror",
            input = buildJsonObject {
                put("repositoryId", repositoryId)
                put("mirrorUrl", mirrorUrl?.let(::JsonPrimitive) ?: JsonNull)
                put("enabled", enabled)
            },
            inputSerializer = JsonElement.serializer(),
        )

    // ── #EXP-2227 (code-view.json): the Code tab's reads, member-readable,
    // both forges (web lib/trpc/repositories.ts `refs` … `files`). A missing
    // path answers null (the screens' not-found state).

    private fun codeAt(repositoryId: String, ref: String, path: String) = buildJsonObject {
        put("repositoryId", repositoryId)
        put("ref", ref)
        if (path.isNotEmpty()) put("path", path)
    }

    private suspend fun <O> codeQuery(accountId: String, path: String, input: JsonObject, out: kotlinx.serialization.KSerializer<O>): O =
        trpc.query(accountId, path = path, input = input, inputSerializer = JsonObject.serializer(), outputSerializer = out)

    /** #EXP-2236: the FIRST page of refs with the repo's counts, or the
     *  matches of [query] (the ref picker's server search). */
    suspend fun codeRefs(accountId: String, repositoryId: String, query: String? = null): com.exponential.app.domain.CodeRefs =
        codeQuery(
            accountId,
            "repositories.refs",
            buildJsonObject {
                put("repositoryId", repositoryId)
                if (query != null) put("query", query)
            },
            com.exponential.app.domain.CodeRefs.serializer(),
        )

    suspend fun codeTree(accountId: String, repositoryId: String, ref: String, path: String): com.exponential.app.domain.CodeTree? =
        codeQuery(accountId, "repositories.tree", codeAt(repositoryId, ref, path), com.exponential.app.domain.CodeTree.serializer().nullable)

    suspend fun codeBlob(accountId: String, repositoryId: String, ref: String, path: String): com.exponential.app.domain.CodeBlob? =
        codeQuery(accountId, "repositories.blob", codeAt(repositoryId, ref, path), com.exponential.app.domain.CodeBlob.serializer().nullable)

    suspend fun codeReadme(accountId: String, repositoryId: String, ref: String, path: String): com.exponential.app.domain.CodeBlob? =
        codeQuery(accountId, "repositories.readme", codeAt(repositoryId, ref, path), com.exponential.app.domain.CodeBlob.serializer().nullable)

    suspend fun codeLastCommits(accountId: String, repositoryId: String, ref: String, path: String): com.exponential.app.domain.CodeLastCommits? =
        codeQuery(accountId, "repositories.lastCommits", codeAt(repositoryId, ref, path), com.exponential.app.domain.CodeLastCommits.serializer().nullable)

    suspend fun codeBlame(accountId: String, repositoryId: String, ref: String, path: String): com.exponential.app.domain.CodeBlame? =
        codeQuery(accountId, "repositories.blame", codeAt(repositoryId, ref, path), com.exponential.app.domain.CodeBlame.serializer().nullable)

    suspend fun codeLog(accountId: String, repositoryId: String, ref: String, path: String, cursor: String? = null, limit: Int? = null): com.exponential.app.domain.CodeLog =
        codeQuery(
            accountId,
            "repositories.log",
            buildJsonObject {
                put("repositoryId", repositoryId)
                put("ref", ref)
                if (path.isNotEmpty()) put("path", path)
                if (cursor != null) put("cursor", cursor)
                if (limit != null) put("limit", limit)
            },
            com.exponential.app.domain.CodeLog.serializer(),
        )

    suspend fun codeFiles(accountId: String, repositoryId: String, ref: String): com.exponential.app.domain.CodeFiles =
        codeQuery(accountId, "repositories.files", buildJsonObject { put("repositoryId", repositoryId); put("ref", ref) }, com.exponential.app.domain.CodeFiles.serializer())

    /**
     * #EXP-2176 (owners): the GitHub sync: `mirror` | `import` | `none`.
     * [token] null = keep the stored one (the key stays absent).
     */
    suspend fun setSync(accountId: String, repositoryId: String, mode: String, url: String?, token: String? = null) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.setSync",
            input = buildJsonObject {
                put("repositoryId", repositoryId)
                put("mode", mode)
                put("url", url?.let(::JsonPrimitive) ?: JsonNull)
                token?.takeIf { it.isNotBlank() }?.let { put("token", it) }
            },
            inputSerializer = JsonElement.serializer(),
        )

    /** #EXP-1616 (owners): restore a backup bundle (a device job). */
    suspend fun restore(accountId: String, repositoryId: String, backupId: String) =
        trpc.mutationUnit(
            accountId,
            path = "repositories.restore",
            input = RestoreInput(repositoryId, backupId),
            inputSerializer = RestoreInput.serializer(),
        )
}
