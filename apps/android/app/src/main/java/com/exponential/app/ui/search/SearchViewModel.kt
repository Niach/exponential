package com.exponential.app.ui.search

import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.ResolvedIssueStatus
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.IssuesApi
import com.exponential.app.data.api.SearchIssueHit
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.AgentDefinitionEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.domain.IssueIndex
import com.exponential.app.domain.IssueSearch
import com.exponential.app.domain.IssueSearchPhrase
import com.exponential.app.domain.Chats
import com.exponential.app.domain.FindInChat
import com.exponential.app.domain.SearchList
import com.exponential.app.domain.SessionTree
import com.exponential.app.data.chatstore.ChatStoreManager
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.SessionIssueEntity
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import com.exponential.app.data.crossTeamOrder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.FlowPreview
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.transformLatest

// The global issue search (#EXP-1382, search-list.json TYPING), hybrid local +
// server, over EVERY member team (#EXP-2109: no active team):
//   - Fast path: the shared `IssueSearch` engine (EXP-892 — identifier before
//     title before description, one ranking ×4) over their issues
//     (local Room data). The rows are PREPARED once per issues emission
//     (status resolved, timestamps parsed) and every keystroke ranks them on
//     Dispatchers.Default, so the field paints every keystroke at once.
//   - Augmentation: the server-side full-text `issues.search` (title +
//     description + comment text), one request per team, on the debounced
//     query; it appends whatever the local rank missed. Server errors degrade
//     silently to local-only — typing is never blocked on the network.
// EXP-922: one flat relevance-ordered
// list (undone issues first), the same limit and copy as the other clients.

/**
 * EXP-922: ONE flat ranked row — the web sheet's and the desktop palette's
 * shape. The board rides ALONG the issue (it draws the row's sub-line) instead
 * of banding the list into per-board sections, so the four surfaces list the
 * same rows in the same single relevance order. [board] is null only while a
 * server hit's board has not synced.
 */
data class SearchResult(
    val issue: IssueEntity,
    val board: BoardEntity?,
    /** P53: the issue's RESOLVED team status row (statusId, then the anchor). */
    val status: ResolvedIssueStatus = IssueStatusResolver.backlogDefault,
)

data class SearchState(
    // The query the current results were computed for; blank means "show the
    // idle search hint".
    val query: String = "",
    val results: List<SearchResult> = emptyList(),
    /** #EDE-99: the Chats rows (the store's answer, the previous query's while [chatsLoading]). */
    val chats: List<SearchList.ChatRow> = emptyList(),
    /** #EDE-99: the store answers a newer query than [chats]'. */
    val chatsLoading: Boolean = false,
    /** #EDE-99 `globalSections`: untitled = today's flat issue list. */
    val sections: SearchList.Sections = SearchList.Sections(false, emptyList(), null, false),
    /** #EDE-99: this client has a chat store (the placeholder names chats). */
    val store: Boolean = false,
    /**
     * #NEW-133 (search-list.json SUGGESTION): the `Search: <query>` row a
     * recognised sentence puts on top (never counted); null = no sentence.
     */
    val suggestion: SearchList.SearchSuggestion? = null,
)

/** EXP-922: the ONE limit every search surface on every client uses. */
private const val MAX_RESULTS = IssueSearch.DEFAULT_LIMIT

/**
 * #EXP-1382: one issue prepared ONCE per issues emission — its result (board +
 * resolved status) and its timestamps parsed — so a keystroke only ranks.
 */
private class PreparedRow(
    val result: SearchResult,
    /** #NEW-21: the filing member (`users` by `creator_id`) and agent (`agents` by `creator_agent_id`). */
    creator: UserEntity? = null,
    creatorAgent: AgentDefinitionEntity? = null,
) : IssueSearch.Row {
    private val issue get() = result.issue
    override val id: String get() = issue.id
    override val identifier: String get() = issue.identifier
    override val title: String get() = issue.title
    override val description: String? get() = issue.description
    override val createdAt: String? get() = issue.createdAt
    override val updatedAt: String? get() = issue.updatedAt
    override val status: String? get() = issue.status
    override val createdAtMs: Long = IssueSearch.epochMs(issue.createdAt)
    override val updatedAtMs: Long = IssueSearch.epochMs(issue.updatedAt)
    override val creatorName: String? = creator?.name
    override val creatorEmail: String? = creator?.email
    override val creatorAgentName: String? = creatorAgent?.name

    /** #NEW-132: the resolved team status row's name, for `status:`. */
    override val statusName: String? get() = result.status.name
}

/** The prepared pool. */
private class SearchPool(
    val rows: List<PreparedRow> = emptyList(),
    val boardsById: Map<String, BoardEntity> = emptyMap(),
    val statusesByTeam: Map<String, List<ResolvedIssueStatus>> = emptyMap(),
    /** #NEW-133: the synced users (the creator names' rows) the phrase grammar turns into `by:`. */
    val members: List<IssueSearchPhrase.Member> = emptyList(),
) {
    val byId: Map<String, PreparedRow> = rows.associateBy { it.id }
}

@OptIn(FlowPreview::class, ExperimentalCoroutinesApi::class)
@HiltViewModel
class SearchViewModel @Inject constructor(
    auth: AuthRepository,
    holder: DatabaseHolder,
    private val issuesApi: IssuesApi,
    private val chatStores: ChatStoreManager,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    // Reactive account + team scoping (no constructor-time DB snapshot).
    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)
    private val teamIds: Flow<List<String>> = dbFlow
        .flatMapLatest { db -> db?.teamDao()?.observeAll() ?: flowOf(emptyList()) }
        .map { rows -> crossTeamOrder(rows).map { it.id } }
        .distinctUntilChanged()

    // Raw input updates on every keystroke (the field itself stays responsive
    // via local Compose state); the local rank follows a short debounce, the
    // server round trip a longer one.
    private val _query = MutableStateFlow("")
    fun setQuery(query: String) {
        _query.value = query
    }

    private val rankQuery = _query.map { it.trim() }.debounce(80).distinctUntilChanged()
    private val serverQuery = _query.map { it.trim() }.debounce(250).distinctUntilChanged()

    /**
     * #EXP-2562: the rank's pool, held by the shared core: fed the rows that
     * changed on each issues emission, one call per keystroke (both on
     * Dispatchers.Default).
     */
    private val issueIndex = IssueIndex<PreparedRow>()
    private val toSync = kotlinx.coroutines.channels.Channel<List<PreparedRow>>(kotlinx.coroutines.channels.Channel.CONFLATED)

    init {
        // Filled beside the pool, never in front of it: until it holds a
        // pool, that pool ranks in Kotlin (IssueIndex.rank).
        viewModelScope.launch(Dispatchers.Default) { for (rows in toSync) runCatching { issueIndex.sync(rows) } }
    }

    override fun onCleared() {
        toSync.close()
        issueIndex.close()
    }

    /** Every team's issues, boards and statuses, prepared once per emission. */
    private val pool: Flow<SearchPool> = dbFlow.flatMapLatest { db ->
        if (db == null) {
            flowOf(SearchPool())
        } else {
            combine(
                db.issueDao().observeAll(),
                db.boardDao().observeAll(),
                db.issueStatusDao().observeAll(),
                // #NEW-21: `by:` matches the filing member's name/email and agent's name.
                db.userDao().observeAll(),
                db.agentDefinitionDao().observeAll(),
            ) { issues, boards, statusRows, users, agents ->
                val boardsById = boards.associateBy { it.id }
                val usersById = users.associateBy { it.id }
                val agentsById = agents.associateBy { it.id }
                val statuses = statusRows.groupBy { it.teamId }.mapValues { (_, rows) -> IssueStatusResolver.teamStatuses(rows) }
                SearchPool(
                    rows = issues.mapNotNull { issue ->
                        val board = boardsById[issue.boardId] ?: return@mapNotNull null
                        PreparedRow(
                            SearchResult(issue, board, IssueStatusResolver.resolve(issue, statuses[board.teamId].orEmpty())),
                            creator = issue.creatorId?.let(usersById::get),
                            creatorAgent = issue.creatorAgentId?.let(agentsById::get),
                        )
                    },
                    boardsById = boardsById,
                    statusesByTeam = statuses,
                    members = users.map { IssueSearchPhrase.Member(name = it.name, email = it.email) },
                ).also { toSync.trySend(it.rows) }
            }
        }
    }.flowOn(Dispatchers.Default)

    /**
     * A server response pinned to the query it answered, so a slow response
     * can never be merged under a fresher query's results.
     */
    private data class ServerSearch(val query: String = "", val hits: List<SearchIssueHit> = emptyList())

    // `issues.search`, one request per member team. `transformLatest` cancels
    // the in-flight round trips whenever the query, account or teams change;
    // a failure collapses to "no extra hits".
    private val serverSearch: Flow<ServerSearch> = combine(
        screenAccountId,
        teamIds,
        serverQuery,
    ) { accountId, teams, query -> Triple(accountId, teams, query) }
        .distinctUntilChanged()
        .transformLatest { (accountId, teams, query) ->
            // Clear stale hits for the new query immediately (local-only view
            // renders while the round trip runs).
            emit(ServerSearch(query))
            if (accountId == null || query.isEmpty()) return@transformLatest
            val hits = coroutineScope {
                teams.map { teamId ->
                    async {
                        try {
                            issuesApi.search(accountId, teamId, query, limit = MAX_RESULTS)
                        } catch (e: CancellationException) {
                            throw e
                        } catch (_: Exception) {
                            // Offline / server error / stale membership: the local
                            // fast path already rendered — never surface.
                            emptyList()
                        }
                    }
                }.awaitAll().flatten()
            }
            emit(ServerSearch(query, hits))
        }

    // The rank: a flow on Dispatchers.Default over the prepared pool.
    private val issueState: Flow<SearchState> = combine(pool, rankQuery, serverSearch) { pool, query, server ->
        Triple(pool, query, server)
    }
        .mapLatest { (pool, query, server) -> rank(pool, query, server) }
        .flowOn(Dispatchers.Default)

    // ── #EDE-99 (search-list.json CHATS): the chat store's `searchAll` ──────
    // The find-in-chat query, asked `debounceMs` after the last keystroke on
    // Dispatchers.IO (the store's own context); `collectLatest` drops an older
    // answer the moment a newer query arrives. The previous rows stay (with
    // the Section's spinner) until the newer answer replaces them.

    /** The store's answer: [query] = the query [chats] answered, [asking] = the one in flight. */
    private data class ChatAnswer(
        val query: String = "",
        val chats: List<SearchList.ChatMatch> = emptyList(),
        val asking: String? = null,
        val store: Boolean = false,
    )

    private val chatAnswer = MutableStateFlow(ChatAnswer(store = chatStores.hasStore))

    init {
        viewModelScope.launch {
            _query.map(FindInChat::query).debounce(SearchList.Chats.DEBOUNCE_MS).distinctUntilChanged().collectLatest { query ->
                if (query.isEmpty()) {
                    chatAnswer.value = ChatAnswer(store = chatStores.hasStore)
                    return@collectLatest
                }
                chatAnswer.update { it.copy(asking = query, store = it.store || chatStores.hasStore) }
                val chats = chatStores.searchAll(query, FindInChat.HITS_MAX)
                chatAnswer.value = ChatAnswer(query, chats.orEmpty(), asking = null, store = chats != null)
            }
        }
    }

    /** The synced roots (+ the viewer's personal team, the Assistant's chat), by id. */
    private class TeamRoots(
        val roots: Map<String, SessionEntity> = emptyMap(),
        val links: List<SessionIssueEntity> = emptyList(),
        val agentNames: Map<String, String> = emptyMap(),
    )

    private val teamRoots: Flow<TeamRoots> = combine(dbFlow, screenUserId) { db, me -> db to me }.flatMapLatest { (db, me) ->
        if (db == null) {
            flowOf(TeamRoots())
        } else {
            combine(
                db.sessionDao().observeAll(),
                db.teamDao().observeAll(),
                db.sessionIssueDao().observeAll(),
                db.agentDefinitionDao().observeAll(),
            ) { sessions, teams, links, agents ->
                val synced = teams.map { it.id }
                // The chat list's rule: every member team's roots, plus the
                // viewer's own in no synced team (the global Assistant).
                val roots = sessions.filter { row ->
                    row.isRoot && row.appId == null &&
                        (row.teamId in synced || (me != null && row.userId == me))
                }.associateBy { it.id }
                TeamRoots(roots, links.filter { it.sessionId in roots }, agents.associate { it.id to it.name })
            }
        }
    }.flowOn(Dispatchers.Default)

    /** The Chats rows of the answer: roots the viewer syncs, at most `chatsMax`. */
    private val chatRows: Flow<List<SearchList.ChatRow>> = combine(chatAnswer, teamRoots, pool, dbFlow) { answer, roots, pool, db ->
        ChatInputs(answer, roots, pool, db)
    }.mapLatest { (answer, team, pool, db) ->
        if (answer.query.isEmpty() || answer.chats.isEmpty()) return@mapLatest emptyList()
        val hitRoots = answer.chats.mapNotNull { team.roots[it.rootId] }
        val digests = hitRoots.flatMap { row -> Chats.digestMessages(row.id, Chats.parseDigest(row.digest)) }
        val titler = SessionTree.titler(
            team.links.filter { link -> hitRoots.any { it.id == link.sessionId } }.map(SessionTree::sessionIssue),
            pool.rows.map { SessionTree.issue(it.result.issue) },
            digests,
        )
        val roots = hitRoots.associate { row ->
            val agent = row.agentId?.takeIf { it.isNotEmpty() }
            row.id to SearchList.ChatRoot(
                title = agent?.let(team.agentNames::get)?.takeIf { it.isNotBlank() } ?: titler(SessionTree.session(row)),
                agent = agent != null,
            )
        }
        val messageIds = answer.chats.mapNotNull { it.hit.messageId.takeIf { _ -> it.hit.kind == "message" } }
        val authors = HashMap<String, String>()
        digests.forEach { if (it.id in messageIds) authors[it.id] = it.authorKind }
        if (db != null && messageIds.isNotEmpty()) {
            runCatching { db.messageDao().rawByIds(messageIds) }.getOrNull()?.forEach { authors[it.id] = it.authorKind }
        }
        val nowMs = System.currentTimeMillis()
        SearchList.globalChatRows(
            query = answer.query,
            now = SessionTree.nowIso(nowMs),
            utcOffsetMinutes = Chats.deviceUtcOffsetMinutes(nowMs),
            chats = answer.chats,
            roots = roots,
            messageAuthors = authors,
        )
    }.flowOn(Dispatchers.Default)

    private data class ChatInputs(
        val answer: ChatAnswer,
        val roots: TeamRoots,
        val pool: SearchPool,
        val db: com.exponential.app.data.db.ExponentialDatabase?,
    )

    // The list: issues, then (with a store and a query) the Chats section.
    val state: StateFlow<SearchState> = combine(issueState, chatRows, chatAnswer, _query) { issues, rows, answer, raw ->
        val query = FindInChat.query(raw)
        val loading = query.isNotEmpty() && (answer.asking != null || answer.query != query)
        val shown = if (answer.query.isEmpty()) emptyList() else rows
        val store = answer.store || chatStores.hasStore
        issues.copy(
            chats = shown,
            chatsLoading = loading,
            store = store,
            sections = SearchList.globalSections(issues.query, issues.results.size, if (store) SearchList.ChatsState(shown.size, loading) else null),
        )
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SearchState())

    private fun rank(pool: SearchPool, query: String, server: ServerSearch): SearchState {
        if (query.isEmpty()) return SearchState(query = "")
        val localMatches = issueIndex.rank(pool.rows, query, limit = MAX_RESULTS)

        // Merge (the shared splice): local matches first, then the
        // server-found issues the local ranking missed (description / comment
        // hits), deduped by id in server relevance order. A hit that exists in
        // local Room renders as its live local row; an unsynced hit renders
        // from the returned fields (a placeholder entity — the row only shows
        // identifier/title/status/priority).
        val matches: List<SearchResult> = if (server.query == query && server.hits.isNotEmpty()) {
            IssueSearch.mergeServerHits(localMatches, server.hits, limit = MAX_RESULTS) { hit ->
                pool.byId[hit.id] ?: pool.boardsById[hit.boardId]?.let { board ->
                    val issue = placeholderIssue(hit)
                    PreparedRow(SearchResult(issue, board, IssueStatusResolver.resolve(issue, pool.statusesByTeam[board.teamId].orEmpty())))
                }
                // No local board to show the row under (sync lag / trashed
                // board) — dropped.
            }.map { it.result }
        } else {
            localMatches.map { it.result }
        }
        // EXP-922: ONE flat list in the ranked order — no board bands.
        return SearchState(query = query, results = matches, suggestion = SearchList.suggestion(query, pool.members))
    }
}

/**
 * Render-only stand-in for a server hit that isn't in local Room yet.
 * [com.exponential.app.ui.issue.IssueRow] reads identifier/title/status/
 * priority/dueDate only, so the synthesized bookkeeping fields never show.
 */
private fun placeholderIssue(hit: SearchIssueHit): IssueEntity = IssueEntity(
    id = hit.id,
    boardId = hit.boardId,
    number = hit.identifier.substringAfterLast('-').toIntOrNull() ?: 0,
    identifier = hit.identifier,
    title = hit.title,
    status = hit.status,
    priority = hit.priority,
    creatorId = null,
    sortOrder = 0.0,
    createdAt = "",
    updatedAt = "",
)
