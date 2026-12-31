package com.exponential.app.ui.chat

import com.exponential.app.data.db.observeResultCards
import com.exponential.app.data.db.observeFirstTitleRows
import com.exponential.app.data.db.keyedMessages
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.AnswerInput
import kotlinx.serialization.json.JsonObject
import com.exponential.app.data.api.IssueImagesApi
import com.exponential.app.data.api.IssuesApi
import com.exponential.app.data.api.PullRequestsApi
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.StartSuggestionInput
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.steer.SteerConnection
import com.exponential.app.data.steer.SteerConnectionStore
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.Dock
import com.exponential.app.domain.TaskQueueBackgroundInput
import com.exponential.app.domain.TaskQueueInput
import com.exponential.app.domain.TaskQueueTaskInput
import com.exponential.app.domain.TaskQueues
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.openWaits
import kotlinx.coroutines.Job
import com.exponential.app.domain.DomainContract
import com.exponential.app.ui.steer.steerDeviceFlow
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.scope.ScopeStore
import com.exponential.app.data.scope.ScopeSurface
import com.exponential.app.domain.ScopePicker
import com.exponential.app.data.db.BoardEntity
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.outbox.AnswerOutbox
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.IssueStatusEntity
import com.exponential.app.data.db.PullRequestEntity
import com.exponential.app.data.db.PullRequestIssueEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.IssueStatusResolver
import com.exponential.app.domain.ResolvedIssueStatus
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.InboxRoute
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.steer.SessionSender
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import com.exponential.app.domain.Chats
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch

/** #EXP-1380: every session id a card of [messages] names (`sessionId` on
 *  the card or on one of its items), sorted — the sessions outside the tree
 *  a chat's cards draw (their rows + titles). */
internal fun referencedSessionIds(messages: List<SessionTree.Message>): List<String> {
    val out = sortedSetOf<String>()
    fun take(element: kotlinx.serialization.json.JsonElement?) {
        val obj = element as? JsonObject ?: return
        (obj["sessionId"] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
            ?.takeIf { it.isNotEmpty() }?.let(out::add)
    }
    for (message in messages) {
        val card = message.card ?: continue
        take(card)
        for (value in card.values) (value as? kotlinx.serialization.json.JsonArray)?.forEach(::take)
    }
    return out.toList()
}

/** S-3: the sessions the messages were posted by (`authorSessionId`), sorted —
 *  a row from ANOTHER session links it (its row + title). */
internal fun authorSessionIds(messages: List<SessionTree.Message>): List<String> =
    messages.mapNotNullTo(sortedSetOf()) { it.authorSessionId?.takeIf { id -> id.isNotEmpty() } }.toList()

/** #EXP-1399: the ORIGIN message ids the `ask` mirrors name (an agent's
 *  conversation watching another chat draws THAT card, read from its
 *  message), sorted. */
internal fun askOriginIds(messages: List<SessionTree.Message>): List<String> {
    val out = sortedSetOf<String>()
    for (message in messages) {
        val card = message.card ?: continue
        if ((card["kind"] as? kotlinx.serialization.json.JsonPrimitive)?.content != DomainContract.messageCardKindAsk) continue
        (card["messageId"] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
            ?.takeIf { it.isNotEmpty() }?.let(out::add)
    }
    return out.toList()
}

/** The thing a chat menu call names (`Couldn't stop the chat`). */
private const val CHAT_THING = "the chat"

/**
 * EXP-1291: ONE chat (a root session of kind `thread`) or ONE
 * agent channel (a root of kind `agent`) — the same conversation screen
 * (lane CHAT owns the UI). Keyed by the route's `sessionId` (the ROOT).
 * [view] = [SessionTree.buildSessionChat] over the synced tree, re-built
 * every second so the session cards' elapsed ladder ticks.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class ChatViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val sessionsApi: SessionsApi,
    private val answerOutbox: AnswerOutbox,
    private val sender: SessionSender,
    private val issuesApi: IssuesApi,
    private val imagesApi: IssueImagesApi,
    private val pullRequestsApi: PullRequestsApi,
    private val steerStore: SteerConnectionStore,
    private val scopes: ScopeStore,
    // #EXP-2744: the tree's ended children load when the chat opens.
    private val sessionRows: com.exponential.app.data.electric.SessionRows,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    /** The ROOT session id (`chat/{sessionId}`). */
    val rootId: String = savedStateHandle["sessionId"] ?: ""

    /** The tab key the screen opens on (`chat/{id}?tab=guide`); null = the
     *  Conversation. */
    val initialTab: String? = savedStateHandle["tab"]

    /** #EXP-1662: the plan card a way in opened the plan tab on. */
    val initialPlan: String? = savedStateHandle["plan"]

    /** needs-you.json: the waiting card a way in centres in the Conversation. */
    val initialCard: String? = savedStateHandle["card"]

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** The synced root row; null while loading or once it is gone. */
    val root: StateFlow<SessionEntity?> =
        dbFlow.scopedQuery<SessionEntity?>(null) { it.sessionDao().observeById(rootId) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2744: the tree's children are still loading (only the live
     *  ones sync up front). */
    private val _treeLoading = MutableStateFlow(true)
    val treeLoading: StateFlow<Boolean> = _treeLoading

    init {
        viewModelScope.launch {
            // #EXP-2782: the chat's own server, never the default's.
            screenAccountId.value?.let { sessionRows.tree(it, rootId) }
            _treeLoading.value = false
        }
    }

    /** Every session of the tree (the root + its children), creation order. */
    val tree: StateFlow<List<SessionEntity>> =
        dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeTree(rootId) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The chat's linked issues, in the chat's order (the header chips). */
    val issues: StateFlow<List<IssueEntity>> = combine(
        dbFlow.scopedQuery(emptyList()) { it.sessionIssueDao().observeByRoot(rootId) },
        dbFlow.scopedQuery(emptyList()) { it.issueDao().observeAllBrief() },
    ) { links, all ->
        val byId = all.associateBy { it.id }
        links.mapNotNull { byId[it.issueId] }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-2079 (agent-settings.json `assistant.chatTeams`): the teams every
     *  list of the chat reads (`#` issues, `@` members, Link / New issue,
     *  links): the chat's team while it is synced, else (the Assistant's
     *  chat in its member's personal team) the turn's teams: the root's
     *  Teams pick, else every synced team, in the cross-team order. */
    val chatTeamIds: StateFlow<List<String>> =
        com.exponential.app.data.chatTeamIdsFlow(
            dbFlow,
            root.map { it?.teamId?.takeIf { id -> id.isNotEmpty() } },
            root.map { it?.scopeTeamIdList },
        ).flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    /** The chat's pull requests (opening order) — the Guide's PRs. */
    val pullRequests: StateFlow<List<PullRequestEntity>> =
        dbFlow.scopedQuery(emptyList<PullRequestEntity>()) { it.pullRequestDao().observeByRoot(rootId) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The team's pull requests — the open-stack walk behind the Guide's
     *  `Merge stack` (a stack may reach PRs outside this chat). #EXP-2079:
     *  the teams of the chat's OWN pull requests, then the chat teams (the
     *  Assistant's chat sits in a personal team that holds none). */
    val teamPullRequests: StateFlow<List<PullRequestEntity>> =
        com.exponential.app.data.teamByTeamFlow(
            dbFlow,
            combine(pullRequests, chatTeamIds) { own, teams -> (own.map { it.teamId } + teams).filter { it.isNotEmpty() }.distinct() }
                .distinctUntilChanged(),
        ) { db, team -> db.pullRequestDao().observeByTeam(team) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1611 (pr-checks.json CHECKS LIST): the Guide PR's synced CI
     *  checks (the header `…`'s Checks submenu, the Merge pill's confirm). */
    val guideChecks: StateFlow<List<com.exponential.app.data.db.PullRequestCheckEntity>> =
        combine(dbFlow, pullRequests.map { SessionTree.guidePullRequest(it)?.id }.distinctUntilChanged()) { db, id -> db to id }
            .flatMapLatest { (db, id) ->
                if (db == null || id == null) flowOf(emptyList()) else db.pullRequestCheckDao().observeByPullRequest(id)
            }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-2994 (pr-checks.json FIRST): who put the live Guide PR's checks
     *  first (null = they go in turn). */
    val guideFirst: StateFlow<com.exponential.app.domain.PrChecks.First?> =
        combine(dbFlow, pullRequests.map(::liveGuidePr).distinctUntilChanged()) { db, pr -> db to pr }
            .flatMapLatest { (db, pr) ->
                val by = pr?.checksFirstBy
                when {
                    pr?.checksFirstAt == null -> flowOf(null)
                    db == null || by == null -> flowOf(com.exponential.app.domain.PrChecks.First(null))
                    else -> db.userDao().observeById(by).map { com.exponential.app.domain.PrChecks.First(it?.name?.takeIf(String::isNotBlank)) }
                }
            }
            .distinctUntilChanged()
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2994: a run of our own CI of the live Guide PR is still pending. */
    val guideWaiting: StateFlow<Boolean> =
        combine(dbFlow, pullRequests.map { liveGuidePr(it)?.id }.distinctUntilChanged()) { db, id -> db to id }
            .flatMapLatest { (db, id) ->
                if (db == null || id == null) {
                    flowOf(false)
                } else {
                    db.ciRunDao().observeForPullRequest(id, null)
                        .map { runs -> runs.any { it.state == "pending" && it.provider == "exponential" } }
                }
            }
            .distinctUntilChanged()
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    private fun liveGuidePr(rows: List<PullRequestEntity>): PullRequestEntity? =
        SessionTree.guidePullRequest(rows)?.takeIf { it.state == "open" || it.state == "draft" }

    /** #EXP-2512 (pr-checks.json `prHeld`): the Guide PR's wait on a runner
     *  that declined its job, off the synced CI runs + jobs (null = none). */
    val guideHeld: StateFlow<com.exponential.app.domain.PrChecks.Held?> =
        combine(dbFlow, pullRequests.map { SessionTree.guidePullRequest(it) }.distinctUntilChanged()) { db, pr -> db to pr }
            .flatMapLatest { (db, pr) ->
                val state = pr?.let { com.exponential.app.domain.MergeTrain.prMergeState(it.state, it.mergeState) }
                if (db == null || pr == null || (state != "checks" && state != "testing")) {
                    flowOf(null)
                } else {
                    db.ciRunDao().observeForPullRequest(pr.id, pr.mergeTrainId?.takeIf { it.isNotEmpty() }).flatMapLatest { runs ->
                        if (runs.isEmpty()) {
                            flowOf(null)
                        } else {
                            db.ciJobDao().observeHeld(runs.map { it.id }).map { jobs ->
                                com.exponential.app.domain.PrChecks.prHeld(
                                    state.orEmpty(), pr.id, pr.mergeTrainId,
                                    runs.map { com.exponential.app.domain.PrChecks.HeldRun(it.id, it.pullRequestId, it.mergeTrainId, it.state) },
                                    jobs.map { com.exponential.app.domain.PrChecks.HeldJob(it.runId, it.status, it.position ?: 0, it.heldBy, it.heldReason) },
                                )
                            }.catch { e ->
                                // #ERR-52: an unreadable row degrades to "not held".
                                if (e is android.database.sqlite.SQLiteBlobTooBigException) emit(null) else throw e
                            }
                        }
                    }
                }
            }
            .distinctUntilChanged()
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** S-3 (session-chat.json `chatModeCases`): an agent conversation
     *  paints chat bubbles (`chatMode`), a chat its transcript. */
    val isAgent: StateFlow<Boolean> = root.map {
        com.exponential.app.domain.SessionTree.chatMode(it?.agentId) ==
            com.exponential.app.domain.SessionTree.ChatMode.Bubbles
    }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** NEW-2: an agent conversation's DEFINITION row (`sessions.agent_id`):
     *  the header's coloured icon + name come from it, not the session. */
    val agentDefinition: StateFlow<com.exponential.app.data.db.AgentDefinitionEntity?> =
        root.map { it?.agentId?.takeIf { id -> id.isNotEmpty() } }
            .distinctUntilChanged()
            .flatMapLatest { id ->
                if (id == null) {
                    flowOf(null)
                } else {
                    dbFlow.scopedQuery<com.exponential.app.data.db.AgentDefinitionEntity?>(null) {
                        it.agentDefinitionDao().observeById(id)
                    }
                }
            }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-1380 (TS `useNewestMessages`): the tree's NEWEST
     *  [Chats.CHAT_MESSAGE_LIMIT] messages (Load earlier widens it per chat)
     *  + every waiting card the tree's digests name, however old. */
    private val messagePage: Flow<Chats.MessagePage> = combine(
        Chats.messageLimit(rootId),
        tree.map { rows -> Chats.digestWaitingIds(rows.map { Chats.parseDigest(it.digest) }) }.distinctUntilChanged(),
    ) { limit, ids -> limit to ids }
        .flatMapLatest { (limit, ids) ->
            dbFlow.filterNotNull().flatMapLatest { db ->
                val newest = db.keyedMessages(db.messageDao().observeNewestByRoot(rootId, limit))
                val waiting = if (ids.isEmpty()) flowOf(emptyList()) else db.keyedMessages(db.messageDao().observeByIds(ids))
                combine(newest, waiting) { loaded, cards -> Chats.newestMessagesPage(loaded, cards, limit) }
            }
        }

    /** #EXP-1380 (chats.json PERF): the tree's messages, keyed through
     *  their conversations — the transcript reads THIS tree, never every
     *  synced message. */
    private val sharedPage: Flow<Chats.MessagePage> =
        messagePage.flowOn(Dispatchers.Default).shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    private val treeMessages: Flow<List<SessionTree.Message>> =
        // Only the account's REAL rows (never the signed-out placeholder): the
        // view's first build already holds the whole tree, so the window's
        // first paint pins on the loaded transcript (chats.json WINDOW).
        sharedPage.map { it.rows }
            // One query + one card parse per change, shared by the view and
            // the referenced-session lookup.
            .flowOn(Dispatchers.Default)
            .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    /** waiting-cards.json DEEP LINKS: older messages exist beyond the loaded
     *  page (a deep link's target pages in through [loadEarlierMessages]). */
    val messagesMore: StateFlow<Boolean> =
        sharedPage.map { it.more }.distinctUntilChanged()
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** THE chat's Load earlier: one `windowStep` more messages (TS `loadEarlierMessages`). */
    fun loadEarlierMessages() = Chats.loadEarlierMessages(rootId)

    /** Every message of the tree (the root's conversation + its children's):
     *  the SAME [treeMessages] the view builds from (review of #1218: the
     *  tree's rows are queried once, never twice). */
    val messages: StateFlow<List<SessionTree.Message>> =
        treeMessages.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** results-tab.json: the tree's RESULT cards (a session's own, opened),
     *  the Results tab's and its count's ONE input, older than the window too. */
    val resultCards: StateFlow<List<SessionTree.Message>> =
        // #ERR-19: stamps first, a row loaded only when new or changed, and
        // only RESULT cards kept (never every card of the tree, re-parsed).
        dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { it.messageDao().observeResultCards(rootId) }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** results-tab.json: THE fold of [resultCards] over the [tree] (the Results
     *  page and the tab's count read this ONE list), off the main thread:
     *  hundreds of card rows parse their timestamps and pictures per change.
     *  The ages follow the clock (a minute). */
    val results: StateFlow<List<com.exponential.app.domain.ResultsTab.Result>> = combine(
        tree,
        resultCards,
        flow {
            while (true) {
                emit(System.currentTimeMillis())
                delay(60_000)
            }
        },
    ) { sessions, cards, now ->
        val inputs = resultsTabInputs(sessions, cards)
        com.exponential.app.domain.ResultsTab.resultsTab(now, rootId, inputs.first, inputs.second)
    }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** EXP-1341: the sessions the tree's cards name outside the tree (an
     *  agent channel's `thread_started` → another root): their rows + the
     *  card-less messages their titles read, by id. */
    // S-3: + the sessions the messages came from (a link to another session).
    private val referencedIds: Flow<List<String>> = combine(treeMessages, tree) { messages, treeRows ->
        val inTree = treeRows.mapTo(HashSet()) { it.id }
        (referencedSessionIds(messages) + authorSessionIds(messages)).distinct().sorted().filter { it !in inTree }
    }
        .distinctUntilChanged()

    /** S-3: the root's starter = the conversation of the agent that started
     *  it (`started_by_agent_id`, a root of the same user): its `origin`. */
    private val starterSessions: Flow<List<SessionEntity>> = root
        .map { r -> r?.startedByAgentId?.takeIf { it.isNotEmpty() }?.let { it to r.userId } }
        .distinctUntilChanged()
        .flatMapLatest { key ->
            if (key == null) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeAgentsNoDigest() }
                    .map { rows -> rows.filter { it.agentId == key.first && it.userId == key.second } }
            }
        }

    private val linkedSessions: Flow<List<SessionEntity>> = combine(
        referencedIds.flatMapLatest { ids ->
            if (ids.isEmpty()) {
                flowOf(emptyList())
            } else {
                // #EXP-2744: a card's or an author's session outside the tree loads by id.
                viewModelScope.launch { screenAccountId.value?.let { sessionRows.rows(it, ids) } }
                dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeByIds(ids) }
            }
        },
        starterSessions,
    ) { refs, starters -> (refs + starters).distinctBy { it.id } }

    /** + the roots of those sessions (S-3: a link's agent mark reads its
     *  root's agent), once each. */
    private val referencedSessions: Flow<List<SessionEntity>> = linkedSessions.flatMapLatest { rows ->
        val have = rows.mapTo(HashSet()) { it.id }
        val roots = rows.map { it.rootId.ifEmpty { it.id } }.filter { it !in have && it != rootId }.distinct().sorted()
        if (roots.isEmpty()) {
            flowOf(rows)
        } else {
            dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeByIds(roots) }.map { rows + it }
        }
    }
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    /** S-3: the synced agent definitions by id (the links' marks). */
    val agentMarks: StateFlow<Map<String, com.exponential.app.data.db.AgentDefinitionEntity>> =
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() }
            .map { rows -> rows.associateBy { it.id } }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    // #ERR-19: only a session with no name of its own reads a first prompt
    // (session-title.json rung 3), and only its first usable one.
    private val referencedTitleMessages: Flow<List<SessionTree.Message>> = referencedSessions
        .map { rows -> rows.filter { it.title.isNullOrBlank() }.map { it.id }.sorted() }
        .distinctUntilChanged()
        .flatMapLatest { ids ->
        if (ids.isEmpty()) {
            flowOf(emptyList())
        } else {
            dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { it.keyedMessages(it.messageDao().observeFirstTitleRows(ids)) }
        }
    }

    /** #EXP-1399: the origin messages the tree's `ask` mirrors name outside
     *  the tree (an escalated question / plan card), by id. */
    private val askOrigins: Flow<List<SessionTree.Message>> = treeMessages
        .map { messages ->
            val own = messages.mapTo(HashSet()) { it.id }
            askOriginIds(messages).filter { it !in own }
        }
        .distinctUntilChanged()
        .flatMapLatest { ids ->
            if (ids.isEmpty()) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { it.keyedMessages(it.messageDao().observeByIds(ids)) }
            }
        }

    /** The sessions the tree's CARDS name (their elapsed ladder ticks). */
    private val cardRefIds: Flow<Set<String>> = treeMessages.map { referencedSessionIds(it).toSet() }.distinctUntilChanged()

    /** chats.json PERF: the clock ticks only while a session the chat paints
     *  a CARD for is live (a child, a `thread_started` root: their elapsed
     *  ladder). The root never has a card, so an idle agent chat or a lone
     *  chat builds once per change, never once a second. */
    private val clock: Flow<Unit> = combine(tree, referencedSessions, cardRefIds) { treeRows, refs, cardIds ->
        // S-3: a linked session (an author, the starter) draws no card: no tick.
        treeRows.any { it.id != rootId && !it.isEnded } || refs.any { it.id != rootId && it.id in cardIds && !it.isEnded }
    }
        .distinctUntilChanged()
        .flatMapLatest { live ->
            if (!live) {
                flowOf(Unit)
            } else {
                flow {
                    while (true) {
                        emit(Unit)
                        delay(1_000)
                    }
                }
            }
        }

    /** EXP-1341: the links + issues the tree's (and its named sessions')
     *  titles and chips read. */
    private val linksFlow = dbFlow.scopedQuery(emptyList()) { it.sessionIssueDao().observeAll() }

    /** The OTHER roots the chat's cards name (an agent channel's
     *  `thread_started`), refreshed with every [view] build. */
    @Volatile private var otherRootIds: Set<String> = emptySet()

    /** Whether [sessionId] is ANOTHER root (an agent channel's
     *  `thread_started` card): it opens as a chat, not a raw session. */
    fun isOtherRoot(sessionId: String): Boolean = sessionId != rootId && sessionId in otherRootIds

    /** #EXP-1464: the sessions the last [view] build knew (the tree + the
     *  sessions its rows name + their roots), by id. */
    @Volatile private var knownSessions: Map<String, SessionEntity> = emptyMap()

    /** #EXP-1464: where a Conversation row's session opens (inbox-route.json
     *  `sessionTarget`, the S-3 rule); null = not synced. */
    fun sessionTarget(sessionId: String): InboxRoute.SessionTarget? {
        val session = knownSessions[sessionId] ?: return null
        val sessionRoot = session.rootId.ifEmpty { session.id }
        val root = knownSessions[sessionRoot]
        val agentId = root?.agentId ?: session.agentId
        return InboxRoute.sessionTarget(
            id = session.id,
            rootId = sessionRoot,
            agentId = agentId,
            userId = root?.userId ?: session.userId,
            viewerId = currentUserId.value,
            // #EXP-1990: a team agent's group chat opens its page for every member.
            groupChat = !agentId.isNullOrEmpty() && agentMarks.value[agentId]?.groupChatId == sessionRoot,
        )
    }

    // #EXP-2793: descriptions cut (titles, chips, the `#` ranking only).
    private val allIssues = dbFlow.scopedQuery(emptyList()) { it.issueDao().observeAllBrief() }

    /** EXP-1334: the `parent` relations a linked sub-issue folds by. */
    private val issueParents = dbFlow.scopedQuery(emptyList()) { it.issueRelationDao().observeAll() }
        .map(SessionTree::issueParents)

    /** EXP-1306: every PR ↔ issue link — the Guide stack rail names a PR by
     *  its representative issue. */
    val pullRequestIssues: StateFlow<List<PullRequestIssueEntity>> =
        dbFlow.scopedQuery(emptyList<PullRequestIssueEntity>()) { it.pullRequestIssueDao().observeAll() }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** Every synced issue (the stack rail's row names): THE shared read
     *  itself (#ERR-27), never a StateFlow of its own, which kept a stale
     *  snapshot of the whole table alive in every chat on the back stack. */
    val syncedIssues: Flow<List<IssueEntity>> = allIssues

    /** The previous build's rows by id: an unchanged row keeps its INSTANCE,
     *  so the transcript's items skip recomposition (chats.json PERF). */
    private var lastRows: Map<String, SessionTree.SessionChatRow> = emptyMap()

    /** THE chat view (tabs, rows, composer target); null until the root
     *  syncs. #EXP-1380: built off the main thread over the tree's own rows
     *  (+ the sessions its cards name), re-built per change and, while a
     *  session is live, per clock tick. */
    val view: StateFlow<SessionTree.ChatView?> = combine(
        combine(root, tree, referencedSessions) { r, t, refs -> Triple(r, t, refs) },
        combine(linksFlow, allIssues, issueParents) { l, i, p -> l to i.map { SessionTree.issue(it, p[it.id]) } },
        // A named session's title rows may already be the tree's own: once each.
        // #EXP-1399: + the escalated cards' origin messages.
        combine(treeMessages, referencedTitleMessages, askOrigins) { own, titles, origins ->
            if (titles.isEmpty() && origins.isEmpty()) own else (own + titles + origins).distinctBy { it.id }
        },
        pullRequests,
        clock,
    ) { (rootRow, treeRows, refs), (links, issueRows), messageRows, prs, _ ->
        val r = rootRow ?: return@combine null
        otherRootIds = refs.filter { it.isRoot && it.id != rootId }.mapTo(HashSet()) { it.id }
        val sessions = if (refs.isEmpty()) treeRows else (treeRows + refs).distinctBy { it.id }
        knownSessions = sessions.associateBy { it.id }
        val built = SessionTree.buildSessionChat(
            root = SessionTree.session(r),
            sessions = sessions.map(SessionTree::session),
            sessionIssues = links.map(SessionTree::sessionIssue),
            issues = issueRows,
            messages = messageRows,
            pullRequests = prs.mapNotNull(SessionTree::pullRequest),
            now = SessionTree.nowIso(System.currentTimeMillis()),
            // #NEW-49: an idle session card reads what it waits on.
            waitingCards = true,
        )
        val previous = lastRows
        val rows = built.rows.map { row -> previous[row.id]?.takeIf { it == row } ?: row }
        lastRows = rows.associateBy { it.id }
        built.copy(rows = rows)
    }
        .flowOn(Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _sending = MutableStateFlow(false)
    /** A [send] is in flight. */
    val sending: StateFlow<Boolean> = _sending

    private val _failure = MutableStateFlow<FailedAction?>(null)
    /** FEED-79: a refused write, raised once as an error toast. */
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }

    /**
     * The composer: a message to the ROOT (`sessions.send({sessionId, text,
     * attachmentIds})`; an idle root resumes, an ended chat continues
     * server-side). [onSent] fires only on success (clear the draft then).
     */
    fun send(text: String, attachmentIds: List<String> = emptyList(), onSent: () -> Unit = {}) {
        if (text.isBlank() && attachmentIds.isEmpty()) return
        run("send", "the message", { _sending.value = it }) {
            sender.send(SessionsSendInput.message(rootId, text, attachmentIds), screenAccountId.value)
            onSent()
        }
    }

    /** #EXP-2067 (chat-express.json ACTIONS): a surface press into [sessionId]
     *  (the session whose transcript or result draws it): body + action card. */
    fun sendAction(sessionId: String, post: com.exponential.app.domain.ChatExpress.ActionResult.Post) =
        run("send", "the message") { sender.send(SessionsSendInput.action(sessionId, post.body, post.card.toJson()), screenAccountId.value) }

    /** #EXP-2293: answer a waiting question card of the tree (THE decision
     *  card's Send answer) through THE answer path. */
    fun answerQuestion(
        messageId: String,
        answer: com.exponential.app.ui.chat.AskAnswer,
        settled: (Boolean) -> Unit = {},
    ) = answerCard(
        "the question",
        AnswerInput(
            messageId = messageId,
            answer = answer.answer,
            answers = answer.answers?.let(AnswerInput::questionAnswers),
            surfaceData = answer.surfaceData,
            attachmentIds = answer.attachmentIds,
            annotations = answer.annotations,
        ),
        settled,
    )

    /** #EXP-1561 (waiting-cards.json DISMISS): dismiss a waiting question or
     *  plan card through THE answer path (`dismissed: true` alone). */
    fun dismissCard(messageId: String, settled: (Boolean) -> Unit = {}) =
        answerCard("the card", AnswerInput.dismiss(messageId), settled, verb = "dismiss")

    /** #EXP-2937: a KEPT answer settles false (the card keeps its picks); the
     *  outbox locks the card and says so. */
    private fun answerCard(thing: String, input: AnswerInput, settled: (Boolean) -> Unit, verb: String = "answer") {
        var sent = false
        run(verb, thing, settled = { ok -> settled(ok && sent) }) { accountId ->
            sent = answerOutbox.answer(accountId, input, thing) is AnswerOutbox.Result.Sent
        }
    }

    // ── EXP-1323: read marks, suggested tasks, the live tail ────────────────

    /** Stamp the viewer's read of the chat (its root); background, so a
     *  failure stays silent (feedback-states: background never toasts). */
    fun markRead() {
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            try {
                sessionsApi.markRead(accountId, rootId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
            }
        }
    }

    private val _suggestionPending = MutableStateFlow<Set<String>>(emptySet())
    /** In-flight suggestion keys (`suggestionKey`): their buttons spin. */
    val suggestionPending: StateFlow<Set<String>> = _suggestionPending

    private fun suggestionCall(key: String, verb: String, thing: String, call: suspend (accountId: String) -> Unit) {
        if (key in _suggestionPending.value) return
        run(verb, thing, busy = { on ->
            _suggestionPending.value = if (on) _suggestionPending.value + key else _suggestionPending.value - key
        }, call = call)
    }

    /** Start (a child of the posting session; Options: a device / a model). */
    fun startSuggestion(messageId: String, itemId: String, deviceId: String? = null, model: String? = null) =
        suggestionCall(suggestionKey(messageId, itemId), "start", "the task") { accountId ->
            sessionsApi.startSuggestion(
                accountId,
                StartSuggestionInput(messageId = messageId, itemId = itemId, where = "child", deviceId = deviceId, model = model),
            )
        }

    /** Do it here: the item goes to the posting session as a message. */
    fun suggestionHere(messageId: String, itemId: String) =
        suggestionCall(suggestionKey(messageId, itemId), "send", "the task") { accountId ->
            sessionsApi.startSuggestion(accountId, StartSuggestionInput(messageId = messageId, itemId = itemId, where = "here"))
        }

    fun startAllSuggestions(messageId: String) =
        suggestionCall(suggestionKey(messageId), "start", "the tasks") { accountId ->
            sessionsApi.startAllSuggestions(accountId, messageId)
        }

    fun dismissSuggestion(messageId: String, itemId: String) =
        suggestionCall(suggestionKey(messageId, itemId), "dismiss", "the task") { accountId ->
            sessionsApi.dismissSuggestion(accountId, messageId, itemId)
        }

    fun fileSuggestion(messageId: String, itemId: String) =
        suggestionCall(suggestionKey(messageId, itemId), "file", "the issue") { accountId ->
            sessionsApi.fileSuggestion(accountId, messageId, itemId)
        }

    /** Start on…: the team's ONLINE machines (the synced devices shape).
     *  #EXP-2079: the Assistant's chat = its member's OWN machines. */
    val startDevices: StateFlow<List<SteerDevice>> =
        steerDeviceFlow(dbFlow, com.exponential.app.ui.steer.sessionDeviceTeamFlow(dbFlow, root, screenUserId), screenUserId)
            // #EXP-2473: plus a cloud device a send wakes (`pickable`).
            // #EXP-2746: never a phone (it runs only the launch composer's `local`).
            .map { devices -> devices.orEmpty().filter { it.pickable && !it.isPhone } }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The relay connection behind the live tail, acquired while the root is
     *  live and released when it ends (and in [onCleared]). */
    private var tailConnection: SteerConnection? = null

    private fun releaseTail() {
        tailConnection?.let { steerStore.release(it.codingSessionId) }
        tailConnection = null
    }

    /**
     * EXP-1323: the live tail's relay state ([SessionTree.ChatView.liveSessionId]
     * = the root while it is not ended): the Tasks card + the status line the
     * session view draws. Null = no tail.
     */
    val liveActivity: StateFlow<ActivityFeedState?> = root
        // The SAME rule as [SessionTree.ChatView.liveSessionId] (the root while
        // it is not ended), read off the root row alone: the join must not
        // wait for the whole chat view to build (cold open, large chats).
        .map { row -> row?.takeIf { it.status != DomainContract.sessionStatusEnded }?.id }
        .distinctUntilChanged()
        .flatMapLatest { id ->
            if (id == null) {
                // The root ended (or went away): the tail's connection goes
                // back to the store, never held until the screen closes.
                releaseTail()
                flowOf(null)
            } else {
                val held = tailConnection?.takeIf { it.codingSessionId == id }
                val connection = if (held != null) {
                    held
                } else {
                    releaseTail()
                    steerStore.acquire(id, screenAccountId.value).also { tailConnection = it }
                }
                connection.kick("chat-tail")
                connection.activity
            }
        }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-1545 / #EXP-1678 (dock.json ONE CHILD STREAM): the ONE held
     *  connection on the child [Dock.chatQueueProbe] names (was one per
     *  Live child: opening a chat dialled every child's feed at once, 4 to
     *  9 joins to one device, and the views failed to settle in bursts). */
    private val childConnections = mutableMapOf<String, SteerConnection>()

    private fun releaseChildren(keep: Set<String> = emptySet()) {
        val gone = childConnections.keys.filter { it !in keep }
        for (id in gone) {
            childConnections.remove(id)?.let { steerStore.release(it.codingSessionId) }
            childAttachedAt.remove(id)
        }
    }

    /** One Live child's Dock slice: its stream's last-known slots ([slots] =
     *  dock.json LOCAL FIRST: drawn while it (re)connects, never once over). */
    data class ChildDockState(
        val slots: Boolean,
        val activity: com.exponential.app.ui.session.AgentSessionViewModel.DockActivity,
    )

    private data class LiveChild(val id: String, val activeAt: Long?)

    /** What the probe reads off the held child's stream. */
    private data class HeldChild(val id: String, val phase: AgentPhase, val replayed: Boolean, val open: Boolean)

    /** A child read closed, keyed by its activeAt then (dock.json `closedQueueTtlMs`). */
    private val closedReads = mutableMapOf<String, Pair<Long?, Long>>()
    private val childAttachedAt = mutableMapOf<String, Long>()
    private val heldChild = MutableStateFlow<String?>(null)
    private val probeTick = MutableStateFlow(0)
    private var probeTimer: Job? = null

    private val liveChildren: Flow<List<LiveChild>> = tree
        .map { rows ->
            rows.filter { it.id != rootId && !it.isEnded }
                .map { LiveChild(it.id, (it.lastTurnAt ?: it.startedAt)?.let(WireTimestamps::parseEpochMs)) }
                .sortedBy { it.id }
        }
        .distinctUntilChanged()

    private val rootQueueOpen: Flow<Boolean> = liveActivity
        .map { it != null && queueOpen(it) }
        .flowOn(Dispatchers.Default)
        .distinctUntilChanged()

    private val held: Flow<HeldChild?> = heldChild.flatMapLatest { id ->
        val connection = id?.let(childConnections::get)
        if (id == null || connection == null) {
            flowOf(null)
        } else {
            combine(
                connection.phase,
                connection.replayed,
                connection.activity.map(::queueOpen).flowOn(Dispatchers.Default).distinctUntilChanged(),
            ) { phase, replayed, open -> HeldChild(id, phase, replayed, open) }
        }
    }.distinctUntilChanged()

    /** The probe: which ONE child to hold, side effects (acquire/release) included. */
    private fun probe(children: List<LiveChild>, rootOpen: Boolean, held: HeldChild?): String? {
        val now = System.currentTimeMillis()
        val probes = children.map { child ->
            val seen = closedReads[child.id]
            val remembered = seen != null && seen.first == child.activeAt && now - seen.second < Dock.CLOSED_QUEUE_TTL_MS
            val heldHere = held?.takeIf { it.id == child.id && child.id in childConnections }
            val stream = heldHere?.let {
                Dock.ChildStream(streamPhase(it.phase), it.replayed, now - (childAttachedAt[child.id] ?: now))
            }
            Dock.ChatQueueProbe(child.id, child.activeAt, Dock.chatQueueChildState(heldHere?.open == true, remembered, stream))
        }
        for (p in probes) {
            if (p.state != Dock.ChildQueueState.Closed) continue
            val seen = closedReads[p.sessionId]
            if (seen == null || seen.first != p.activeAt || now - seen.second >= Dock.CLOSED_QUEUE_TTL_MS) {
                closedReads[p.sessionId] = p.activeAt to now
            }
        }
        val wanted = Dock.chatQueueProbe(rootOpen, probes)
        releaseChildren(setOfNotNull(wanted))
        if (wanted != null && wanted !in childConnections) {
            childConnections[wanted] = steerStore.acquire(wanted, screenAccountId.value).also { it.kick("chat-child-probe") }
            childAttachedAt[wanted] = now
            rearmProbe(Dock.PROBE_DEADLINE_MS)
        } else if (wanted == null && children.isNotEmpty() && !rootOpen) {
            // Every child read closed: read them again once the memory runs out.
            rearmProbe(Dock.CLOSED_QUEUE_TTL_MS)
        }
        heldChild.value = wanted
        return wanted
    }

    private fun rearmProbe(afterMs: Long) {
        probeTimer?.cancel()
        probeTimer = viewModelScope.launch {
            delay(afterMs)
            probeTick.value += 1
        }
    }

    /**
     * #EXP-1545 (dock.json CHAT QUEUE) + #EXP-1678 (ONE CHILD STREAM): the
     * held Live child's relay state, by id (at most one): the same
     * per-session connection the session view reads ([SteerConnectionStore]),
     * so its last-known Queue is there at once.
     */
    val childDocks: StateFlow<Map<String, ChildDockState>> =
        combine(liveChildren, rootQueueOpen, held, probeTick) { children, rootOpen, held, _ ->
            probe(children, rootOpen, held)
        }
            .distinctUntilChanged()
            .flatMapLatest { id ->
                val connection = id?.let(childConnections::get)
                if (id == null || connection == null) {
                    flowOf(emptyMap())
                } else {
                    combine(connection.phase, connection.activity) { phase, activity ->
                        mapOf(
                            id to ChildDockState(
                                slots = com.exponential.app.ui.session.dockStreamSlots(phase, sessionEnded = false),
                                activity = com.exponential.app.ui.session.dockActivityOf(activity),
                            ),
                        )
                    }.distinctUntilChanged()
                }
            }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    override fun onCleared() {
        releaseTail()
        releaseChildren()
        super.onCleared()
    }

    /** Decide a `plan` card: [approved] (+ [fresh] = start in a fresh
     *  context), with optional [feedback]. */
    fun decidePlan(
        messageId: String,
        approved: Boolean,
        fresh: Boolean = false,
        feedback: String? = null,
        settled: (Boolean) -> Unit = {},
        answers: Map<String, List<String>>? = null,
        surfaceData: JsonObject? = null,
        /** #EXP-2324: the answer's uploaded pictures and files. */
        attachmentIds: List<String>? = null,
        /** #EXP-2740: the annotated pictures among them. */
        annotations: kotlinx.serialization.json.JsonArray? = null,
    ) =
        answerCard(
            "the plan",
            AnswerInput(
                messageId = messageId,
                decision = if (approved) "approved" else "rejected",
                // ask-dock.json: only an approval starts fresh.
                fresh = if (approved && fresh) true else null,
                feedback = feedback?.takeIf { it.isNotBlank() },
                // EXP-1280: the questions' picks (empty ones left out).
                answers = answers?.filterValues { it.isNotEmpty() }?.takeIf { it.isNotEmpty() }?.let(AnswerInput::planAnswers),
                surfaceData = surfaceData,
                attachmentIds = attachmentIds?.takeIf { it.isNotEmpty() },
                annotations = annotations?.takeIf { it.isNotEmpty() },
            ),
            settled,
        )

    // ── session 58cb32df: the chat's menu (chats.json MENUS) ─────────────────

    /** Delete = `sessions.delete`; [onDeleted] closes the chat's screen back
     *  to the list. S-3: no Stop/End. */
    fun deleteChat(onDeleted: () -> Unit) = run("delete", CHAT_THING, settled = { ok -> if (ok) onDeleted() }) {
        sessionsApi.delete(it, rootId)
    }

    private val _notice = MutableStateFlow<String?>(null)
    /** A non-error notice toast (`copy.toasts.stopNotDelivered`). */
    val notice: StateFlow<String?> = _notice

    fun clearNotice() {
        _notice.value = null
    }

    /** The viewer owns the chat's team (the agent menu's Agent settings). */
    val isOwner: StateFlow<Boolean> = combine(root.map { it?.teamId }.distinctUntilChanged(), screenUserId) { team, user -> team to user }
        .flatMapLatest { (team, user) ->
            if (team.isNullOrEmpty() || user == null) {
                flowOf(false)
            } else {
                dbFlow.scopedQuery(emptyList()) { it.teamMemberDao().observeByTeam(team) }
                    .map { members -> members.any { it.userId == user && it.role == "owner" } }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** The ROOT's device name (the header subtitle); null = none / unknown. */
    val rootDeviceLabel: StateFlow<String?> = combine(
        root.map { it?.deviceId?.takeIf { id -> id.isNotEmpty() } }.distinctUntilChanged(),
        dbFlow.scopedQuery(emptyList()) { it.deviceDao().observeAll() },
    ) { deviceId, devices ->
        deviceId?.let { id -> devices.firstOrNull { it.deviceId == id }?.label?.takeIf { label -> label.isNotBlank() } }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #FEED-263: every synced device's name by its logical id (a wall's `{device}`). */
    val deviceLabels: StateFlow<Map<String, String>> =
        dbFlow.scopedQuery(emptyList()) { it.deviceDao().observeAll() }
            .map { devices -> devices.mapNotNull { d -> d.label.takeIf { it.isNotBlank() }?.let { d.deviceId to it } }.toMap() }
            .flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** The header "+": link issues to the chat. */
    fun linkIssues(issueIds: List<String>) {
        if (issueIds.isEmpty()) return
        run("link", "the issues") { sessionsApi.linkIssues(it, rootId, issueIds) }
    }

    fun unlinkIssue(issueId: String) = run("unlink", "the issue") { sessionsApi.unlinkIssue(it, rootId, issueId) }

    // ── the people + the "+" (link / file an issue) ─────────────────────────

    /** The signed-in user (my queued messages can be revoked). */
    val currentUserId: StateFlow<String?> = screenUserId

    private val teamId: Flow<String?> = root.map { it?.teamId?.takeIf { id -> id.isNotEmpty() } }.distinctUntilChanged()

    /** The chat teams' users (#EXP-2079: one row per person): the chat
     *  rows' `@email` mention pills (LocalMentions), like the issue
     *  detail's comment list. */
    val teamUsers: StateFlow<List<UserEntity>> = chatTeamIds
        .flatMapLatest { teams ->
            if (teams.isEmpty()) flowOf(emptyList())
            else dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeByTeams(teams) }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** EXP-1307: the viewer is a member of the chat's team (the header
     *  `…`'s Close PR, `MergeTrain.mergeMenuEntries`). #EXP-1987
     *  (agent-settings.json `assistant`): a chat whose team is none of the
     *  synced teams (the Assistant's chat in the member's personal team, which
     *  has no team_members rows) and whose starter is the viewer is the
     *  member's own: a member's rights, never a non-member's view. */
    val isMember: StateFlow<Boolean> = combine(teamId, screenUserId, root.map { it?.userId }.distinctUntilChanged()) { team, user, starter ->
        Triple(team, user, starter)
    }
        .flatMapLatest { (team, user, starter) ->
            if (team == null || user == null) flowOf(false)
            else combine(
                dbFlow.scopedQuery(emptyList()) { it.teamMemberDao().observeByTeam(team) },
                dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() },
            ) { members, teams ->
                members.any { it.userId == user } ||
                    com.exponential.app.domain.AgentSettings.Assistant.ownChat(team, starter, teams.map { it.id }, user)
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** EXP-1307: the Guide `…`'s Close PR (after its confirm), without
     *  merging; a failure toasts `Couldn't close the PR`. */
    fun closePullRequest(pullRequestId: String) =
        run("close", "the PR") { pullRequestsApi.close(it, pullRequestId) }

    /** #EXP-1710 (merge-train.json MENU): an owner's Merge now (after the
     *  `merge-now-pr` alert); a failure toasts `Couldn't merge the PR`. */
    fun mergePullRequestNow(pullRequestId: String) =
        run("merge", "the PR") { pullRequestsApi.mergeNow(it, pullRequestId) }

    /** #EXP-1710: Hold auto-merge ([hold] true) / Resume auto-merge. */
    fun holdPullRequest(pullRequestId: String, hold: Boolean) =
        run(if (hold) "hold" else "resume", "auto-merge") { pullRequestsApi.hold(it, pullRequestId, hold) }

    /** #EXP-2994: an owner's Run checks first ([first] true) / Stop running
     *  first; the server's refusal toasts too. */
    fun runChecksFirst(pullRequestId: String, first: Boolean) = run("update", "the order of the checks") { accountId ->
        pullRequestsApi.runFirst(accountId, pullRequestId, first)
            ?.let { _failure.value = FailedAction("update", "the order of the checks", it) }
    }

    /** #EXP-2079: the chat teams' boards, team by team in order. */
    private val teamBoards: Flow<List<BoardEntity>> =
        com.exponential.app.data.teamByTeamFlow(dbFlow, chatTeamIds) { db, team -> db.boardDao().observeByTeam(team) }

    /** The linked issues' resolved statuses by issue id (the issue tabs'
     *  glyphs). #EXP-2079: each against the ISSUE's own team's statuses,
     *  never the session's. */
    val issueStatuses: StateFlow<Map<String, ResolvedIssueStatus>> = combine(
        issues,
        dbFlow.scopedQuery(emptyList<BoardEntity>()) { it.boardDao().observeAll() },
        dbFlow.scopedQuery(emptyList<IssueStatusEntity>()) { it.issueStatusDao().observeAll() },
    ) { linked, boards, rows -> linkedIssueStatuses(linked, boards, rows) }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** The chat teams' issues as search rows — the "+"'s Link an issue list
     *  (#EXP-2079: an identifier found in several teams = the first team's). */
    val linkCandidates: StateFlow<List<IssueRefTarget>> =
        com.exponential.app.ui.markdown.chatTeamIssueRefsFlow(dbFlow, chatTeamIds, allIssues)
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The "+"'s New issue has a board to file on (the row's enabled state). */
    val canFileIssue: StateFlow<Boolean> = combine(issues, teamBoards) { linked, boards ->
        linked.isNotEmpty() || boards.isNotEmpty()
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** #EXP-2249: the board New issue opens on: the first linked issue's, else
     *  the resolver's (a one-team chat is its context); null = the page asks. */
    suspend fun newIssueBoardId(): String? {
        issues.value.firstOrNull()?.boardId?.let { return it }
        val db = dbFlow.first() ?: return null
        val account = screenAccountId.value ?: return null
        val context = ScopePicker.Context(teamId = chatTeamIds.value.singleOrNull())
        return scopes.resolve(
            db, account, screenUserId.value, ScopePicker.Mode.TEAM_BOARD, ScopeSurface.Issue, context = context,
        ).boardId
    }

    /** EXP-892: `issues.search` over the chat teams behind the local rows. */
    suspend fun searchIssues(query: String): List<IssueRefTarget> {
        val accountId = screenAccountId.value ?: return emptyList()
        val teams = chatTeamIds.value.ifEmpty { return emptyList() }
        return try {
            com.exponential.app.ui.markdown.searchChatTeamIssueRefs(issuesApi, accountId, teams, query)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            emptyList()
        }
    }

    /**
     * #EXP-2278 (issue-ref-menu.json): the `#` sheet's pool, every member
     * team's issues (home = the first chat team), and its server pass over all of them.
     */
    val issueRefMenu: StateFlow<com.exponential.app.ui.markdown.IssueRefMenuPool> =
        com.exponential.app.ui.markdown.issueRefMenuFlow(dbFlow, chatTeamIds.map { it.firstOrNull() }, allIssues)
            .flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), com.exponential.app.ui.markdown.IssueRefMenuPool.EMPTY)

    suspend fun searchIssueRefMenu(query: String): List<IssueRefTarget> =
        com.exponential.app.ui.markdown.searchIssueRefMenu(issuesApi, screenAccountId.value, issueRefMenu.value, query)

    private fun run(
        verb: String,
        thing: String,
        busy: ((Boolean) -> Unit)? = null,
        settled: ((Boolean) -> Unit)? = null,
        call: suspend (accountId: String) -> Unit,
    ) {
        viewModelScope.launch {
            val accountId = screenAccountId.value
            if (accountId == null) {
                settled?.invoke(false)
                return@launch
            }
            busy?.invoke(true)
            try {
                call(accountId)
                settled?.invoke(true)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                settled?.invoke(false)
                _failure.value = FailedAction(verb, thing, trpcErrorMessage(t, ""))
            } finally {
                busy?.invoke(false)
            }
        }
    }
}

/** #EXP-2079 (agent-settings.json `assistant.chatTeams` (6)): each linked
 *  issue's status against ITS team's statuses (through its board). */
internal fun linkedIssueStatuses(
    issues: List<IssueEntity>,
    boards: List<BoardEntity>,
    statusRows: List<IssueStatusEntity>,
): Map<String, ResolvedIssueStatus> {
    val statuses = statusRows.groupBy { it.teamId }.mapValues { (_, rows) -> IssueStatusResolver.teamStatuses(rows) }
    val boardTeam = boards.associate { it.id to it.teamId }
    return issues.associate { issue ->
        issue.id to IssueStatusResolver.resolve(issue, statuses[boardTeam[issue.boardId]] ?: IssueStatusResolver.builtinDefaults)
    }
}

/** #EXP-1678: a connection's phase as the child probe reads it. */
private fun streamPhase(phase: AgentPhase): Dock.ChildStream.Phase = when (phase) {
    AgentPhase.Idle, AgentPhase.Connecting -> Dock.ChildStream.Phase.Connecting
    AgentPhase.Live -> Dock.ChildStream.Phase.Live
    AgentPhase.Starting -> Dock.ChildStream.Phase.Starting
    is AgentPhase.Ended -> Dock.ChildStream.Phase.Ended
    is AgentPhase.Closed -> if (phase.reconnecting) Dock.ChildStream.Phase.Connecting else Dock.ChildStream.Phase.Closed
}

/** #EXP-1678: whether a session's Queue has a todo item (dock.json `open`). */
private fun queueOpen(state: ActivityFeedState): Boolean {
    val now = System.currentTimeMillis()
    return TaskQueues.of(
        TaskQueueInput(
            tasks = state.taskList.map { TaskQueueTaskInput(it.content, it.status) },
            backgroundTasks = state.backgroundTasks.map {
                TaskQueueBackgroundInput(id = it.id, kind = it.kind, description = it.description, startedAt = it.startedAt ?: now)
            },
            waits = openWaits(state.feed),
            now = now,
        ),
    )?.todo?.items?.isNotEmpty() == true
}
