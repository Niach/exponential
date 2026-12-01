package com.exponential.app.data.scope

import com.exponential.app.data.auth.SecureStore
import com.exponential.app.data.crossTeamOrder
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.RepositoryEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.domain.ScopePicker
import javax.inject.Inject
import javax.inject.Singleton
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** Which surface's recents a pick belongs to (scope-picker.json `storage.surfaces`). */
enum class ScopeSurface(val wire: String) { Chat("chat"), Issue("issue"), Share("share") }

/** What the ScopePicker draws: the pure world + the rows' art. */
data class ScopeSource(
    val world: ScopePicker.World = ScopePicker.World(emptyList(), emptyList()),
    val teamIcons: Map<String, String?> = emptyMap(),
    val boards: Map<String, BoardEntity> = emptyMap(),
) {
    /** The source held to ONE team (a chat's issue, a sub-issue). */
    fun only(teamId: String): ScopeSource = copy(
        world = world.copy(
            teams = world.teams.filter { it.id == teamId },
            boards = world.boards.filter { it.teamId == teamId },
        ),
    )

    companion object {
        fun of(teams: List<TeamEntity>, boards: List<BoardEntity>, repositories: List<RepositoryEntity> = emptyList()) = ScopeSource(
            world = ScopePicker.World(
                teams = crossTeamOrder(teams).map { ScopePicker.Team(it.id, it.name) },
                // The issue lists' order (sortOrder, ties by id), kept by the
                // model's stable sort.
                boards = boards.sortedBy { it.id }
                    .map { ScopePicker.Board(it.id, it.teamId, it.name, it.prefix, it.sortOrder, it.icon, it.repositoryId) },
                repositories = repositories.map { ScopePicker.Repository(it.id, it.teamId, it.fullName) },
            ),
            teamIcons = teams.associate { it.id to it.iconUrl },
            boards = boards.associateBy { it.id },
        )

        fun flow(db: ExponentialDatabase): Flow<ScopeSource> = combine(
            db.teamDao().observeAll(),
            db.boardDao().observeAll(),
            db.repositoryDao().observeAll(),
            ::of,
        )
    }
}

/**
 * #EXP-2249 (scope-picker.json LAST USED + THE DEFAULT): the recents per
 * account + surface, and the resolver fed from the local store.
 */
@Singleton
class ScopeStore @Inject constructor(private val secureStore: SecureStore) {
    @Serializable
    private data class Stored(val teamId: String, val boardId: String? = null)

    private val json = Json { ignoreUnknownKeys = true }

    // SecureStore isn't observable: readers re-read on every write.
    private val _version = MutableStateFlow(0)
    val version: StateFlow<Int> = _version

    private fun stored(accountId: String, surface: ScopeSurface): List<ScopePicker.Entry>? =
        secureStore.get(ScopePicker.recentKey(accountId, surface.wire))?.let { raw ->
            runCatching { json.decodeFromString<List<Stored>>(raw) }.getOrDefault(emptyList())
                .map { ScopePicker.Entry(it.teamId, it.boardId) }
        }

    private fun write(accountId: String, surface: ScopeSurface, entries: List<ScopePicker.Entry>) {
        secureStore.set(
            ScopePicker.recentKey(accountId, surface.wire),
            json.encodeToString(entries.map { Stored(it.teamId, it.boardId) }),
        )
    }

    /** Newest first. `storage.legacy`: the last opened board seeds `issue` once. */
    fun recents(accountId: String?, surface: ScopeSurface, world: ScopePicker.World): List<ScopePicker.Entry> {
        if (accountId.isNullOrBlank()) return emptyList()
        stored(accountId, surface)?.let { return it }
        if (surface != ScopeSurface.Issue) return emptyList()
        val legacy = secureStore.get(ScopePicker.LEGACY_KEY.replace("{account}", accountId))
        val board = world.boards.firstOrNull { it.id == legacy } ?: return emptyList()
        return listOf(ScopePicker.Entry(board.teamId, board.id)).also { write(accountId, surface, it) }
    }

    /** A SUCCESSFUL create's destination. */
    fun record(accountId: String, surface: ScopeSurface, entry: ScopePicker.Entry, world: ScopePicker.World? = null) {
        if (accountId.isBlank() || entry.teamId.isBlank()) return
        val before = if (world != null) recents(accountId, surface, world) else stored(accountId, surface).orEmpty()
        write(accountId, surface, ScopePicker.recordUse(before, entry))
        _version.value += 1
    }

    /** THE DEFAULT off the local store, [me]'s activity included. */
    suspend fun resolve(
        db: ExponentialDatabase,
        accountId: String,
        me: String?,
        mode: ScopePicker.Mode,
        surface: ScopeSurface,
        context: ScopePicker.Context = ScopePicker.Context(),
        cues: ScopePicker.Cues = ScopePicker.Cues(),
    ): ScopePicker.Default {
        val source = ScopeSource.flow(db).first()
        val activity = if (me == null) {
            emptyMap()
        } else {
            (db.sessionDao().activityByTeam(me) + db.issueDao().activityByTeam(me))
                .groupBy({ it.teamId }, { it.at.replace(' ', 'T') })
                .mapValues { (_, at) -> at.max() }
        }
        val issues = if (cues.issueRefs.isEmpty()) {
            emptyList()
        } else {
            db.issueDao().byIdentifiers(cues.issueRefs.map { it.trim().uppercase() })
                .map { ScopePicker.Issue(it.identifier, it.boardId) }
        }
        val world = source.world.copy(
            teams = source.world.teams.map { it.copy(lastActivityAt = activity[it.id]) },
            issues = issues,
        )
        return ScopePicker.resolveDefault(
            world, mode, context = context, cues = cues, recents = recents(accountId, surface, world),
        )
    }

    companion object {
        private val ISSUE_REF = Regex("(?<![\\w&/])#([A-Za-z][A-Za-z0-9]*-\\d+)")
        private val GITHUB_URL = Regex("https?://(?:www\\.)?github\\.com/\\S+", RegexOption.IGNORE_CASE)

        /** A text's cues: its `#IDENT`s and its first GitHub link. */
        fun cuesOf(text: String): ScopePicker.Cues = ScopePicker.Cues(
            issueRefs = ISSUE_REF.findAll(text).map { it.groupValues[1] }.toList(),
            url = GITHUB_URL.find(text)?.value,
        )
    }
}
