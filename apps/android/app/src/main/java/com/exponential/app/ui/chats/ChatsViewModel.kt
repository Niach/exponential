package com.exponential.app.ui.chats

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.TeamEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.DomainContract
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.domain.Chats
import com.exponential.app.domain.ChatsIndex
import com.exponential.app.domain.NavBadges
import com.exponential.app.domain.NeedsYou
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.keyedMessages
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import com.exponential.app.ui.components.DecisionAsk
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.components.waitingDecisionAsks
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.markdown.chatTeamIssueRefsFlow
import com.exponential.app.ui.steer.SessionSender
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.shareIn
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * EXP-1291 → session 58cb32df CHATS: the Chats TAB's model.
 * #EXP-2109 (chats.json): no active team, so the list covers every member
 * team; #EXP-2547: the phone list, its badge and the row badges = the
 * shared core's ([ChatsIndex]), the Agents section = [Chats.agentChatRows] over
 * [SessionTree.listAgents], the Apps section (#EXP-1733) = [Chats.appChatRows]
 * over every member team's apps, the Needs you entry and page = [needsYouRead]. The menus' calls (Stop = `sessions.end` on the
 * root, Delete = `sessions.delete`, the agent's turn Stop = `sessions.stop`,
 * Compact / New conversation = the builtin lines through `sessions.send`)
 * live here too.
 */
@OptIn(ExperimentalCoroutinesApi::class)
/**
 * #PERF-9: what only the Chats LIST reads (the grouped rows and everything
 * derived from them) stops the moment the list leaves the screen: the usual
 * 5 s grace kept the whole list recomputing on every sync tick of the chat
 * just opened, on the cold open's busiest CPU. The state keeps its last
 * value, so returning shows the last list at once while it recomputes; the
 * nav badge ([chatsBadge], the core's facts alone) is the only derivation
 * that runs under an open chat.
 * #EXP-2244: kept at 0, measured: a tab switch back to Chats draws the kept
 * list in its first frame (no wait a grace period could remove), and the
 * tab roots share ONE model, so Teams and the dock keep it subscribed.
 */
private val LIST_SHARING = SharingStarted.WhileSubscribed(stopTimeoutMillis = 0)

@HiltViewModel
class ChatsViewModel @Inject constructor(
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val sessionsApi: SessionsApi,
    private val sender: SessionSender,
    private val agentsApi: com.exponential.app.data.api.AgentsApi,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel(), ChatsModel {
    /** #EXP-2782: the account this list part shows (one per signed-in server, [AllChats]). */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    /** S-3: the chats list makes sure the viewer has an Assistant (once
     *  per app run; #EXP-2109: no active team). */
    override fun ensureAssistant() {
        viewModelScope.launch {
            com.exponential.app.data.api.AssistantEnsurer.ensureForAccount(agentsApi, screenAccountId.value)
        }
    }

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** #EXP-2696: the viewer's New composer keeps a draft (`new:<userId>`): New wears its dot. */
    override val newDraft: StateFlow<Boolean> = combine(dbFlow, screenUserId) { db, me -> db to me }
        .flatMapLatest { (db, me) ->
            if (db == null || me == null) {
                flowOf(false)
            } else {
                db.composerDraftDao().observeByKey(
                    com.exponential.app.domain.ComposerDraft.Target(com.exponential.app.domain.ComposerDraft.Kind.New, me).key,
                ).map { it != null }
            }
        }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    private val ownedTeams: Flow<Set<String>> =
        com.exponential.app.data.ownedTeamIdsFlow(dbFlow, screenUserId)

    // One shared query per table: the list and the nav badges read
    // these, so they must not each re-run them (and the
    // digest parsing) on every sync tick.
    private val sessionRows = dbFlow.scopedQuery(emptyList()) { it.sessionDao().observeAll() }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    private val pullRequestRows = dbFlow.scopedQuery(emptyList()) { it.pullRequestDao().observeAll() }
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    // EXP-1522: the list's inputs are mapped OFF the main thread and SHARED.
    // Six flows below read them; each used to re-run every query + mapping
    // (digest JSON parsing included) on the main thread per database write,
    // and a send writes a burst of rows right as the screen comes back.
    // #ERR-28: only a changed row is mapped (and its guide / flags parsed) again.
    private val sessionCache = com.exponential.app.data.db.MappedRows(SessionEntity::id, SessionTree::session)
    private val sessions = sessionRows.map { rows -> sessionCache.read(rows) }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    // #ERR-23: every session's digest turned back into messages ONCE per
    // sessions read (session id → its messages): the list's team slice and
    // the per-team badges both read it. Each parsed it on its own before,
    // which kept two to four copies of every digest's messages (and their
    // card JSON trees) on a large account.
    // #ERR-28: only a CHANGED digest is parsed again (Chats.DigestMessagesCache).
    private val digestCache = Chats.DigestMessagesCache()
    private val digestMessagesById = sessionRows.map { rows ->
        // #ERR-35: a child's agent times fold to its newest (only a root's
        // are ever counted): the list's live messages drop ~5x.
        // #EXP-2793: only the agent and app chats' rows read a whole digest;
        // every other session keeps its waiting cards and title lines.
        digestCache.read(
            rows.map { it.id to it.digest },
            children = rows.filter { it.parentId != null }.mapTo(HashSet()) { it.id },
            whole = rows.filter { it.parentId == null && (it.agentId != null || it.appId != null) }.mapTo(HashSet()) { it.id },
        )
    }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    private val issueCache = com.exponential.app.data.db.MappedRows<com.exponential.app.data.db.IssueEntity, SessionTree.Issue>(
        { it.id },
        { SessionTree.issue(it) },
    )

    private val inputs = combine(
        sessions,
        dbFlow.scopedQuery(emptyList()) { it.sessionIssueDao().observeAll() }.map { it.map(SessionTree::sessionIssue) },
        dbFlow.scopedQuery(emptyList()) { it.issueDao().observeAllBrief() }.map { issueCache.read(it) },
        // #EXP-1380 / session e4a04d22: the session DIGESTS (#EXP-1730:
        // `sessions.digest`), never the messages — every list row, preview,
        // unread count and bubble ring reads the server-kept digest turned
        // back into messages (`Chats.digestMessages`, chats.json
        // `digestCases`), so no transcript loads here and a new message
        // re-reads one row. #EXP-2109: every member team's, plus the
        // viewer's personal team's (the Assistant's chat).
        // #EXP-2547: and each digest cell for the core (its parsed
        // messages = the identity that says it did not change).
        sessionRows.combine(digestMessagesById) { rows, byId ->
            rows.flatMap { row -> byId[row.id].orEmpty() } to rows.map { row -> ChatsIndex.Digest(row.id, row.digest, byId[row.id]) }
        },
        // EXP-1323: the viewer's read marks (bold rows + the badges).
        dbFlow.scopedQuery(emptyList()) { it.sessionReadDao().observeAll() }.map { it.map(SessionTree::sessionRead) },
    ) { s, links, issues, (messages, digests), reads -> Inputs(s, links, issues, messages, reads, digests) }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    private data class Inputs(
        val sessions: List<SessionTree.Session>,
        val links: List<SessionTree.SessionIssue>,
        val issues: List<SessionTree.Issue>,
        val messages: List<SessionTree.Message>,
        val reads: List<SessionTree.SessionRead>,
        val digests: List<ChatsIndex.Digest>,
    )

    /** #EXP-1990 (chats.json `chatPreview`): the viewer, and every synced
     *  member's name by id: a teammate's line reads under their name. */
    private val viewerAndMembers: Flow<Pair<String?, Map<String, String>>> = combine(
        screenUserId,
        dbFlow.scopedQuery(emptyList()) { it.userDao().observeAll() }
            .map { users -> users.mapNotNull { user -> user.name?.takeIf { it.isNotBlank() }?.let { user.id to it } }.toMap() }
            .distinctUntilChanged(),
    ) { me, names -> me to names }

    /**
     * #EXP-2547 (P6a of #EXP-2408): the Chats list, its tab badge and the
     * row badges come from the shared core ([ChatsIndex], domain-ffi
     * `session_index`), which holds the synced rows the list reads. Each
     * database emission sends only the rows that changed ([ChatsIndex.sync]);
     * a recompute is one call. It replaced the Kotlin ports
     * (`SessionTree.partitionChats` over every member team, each row's wait,
     * word and wall, `Chats.chatList`, `chatsNavBadge`, `Chats.rowBadges`):
     * measured faster in a release build at 200 sessions / 1,000 messages
     * and ×5 (#EXP-2547's table).
     */
    private val index = ChatsIndex()

    override fun onCleared() {
        index.close()
    }

    /** The core's data version after each database emission. */
    private val indexed: Flow<Long> = combine(
        inputs,
        pullRequestRows,
        dbFlow.scopedQuery(emptyList()) { it.deviceDao().observeAll() }
            .map { devices -> devices.mapNotNull { d -> d.label.takeIf { it.isNotBlank() }?.let { d.deviceId to it } }.toMap() }
            .distinctUntilChanged(),
        viewerAndMembers,
    ) { input, prs, devices, (me, members) ->
        com.exponential.app.domain.perfTrace("ChatsViewModel.sync") {
            index.sync(
                ChatsIndex.Rows(
                    sessions = input.sessions,
                    links = input.links,
                    issues = input.issues,
                    reads = input.reads,
                    pullRequests = prs,
                    digests = input.digests,
                    members = members,
                    devices = devices,
                    viewer = me,
                ),
            )
        }
    }.flowOn(Dispatchers.Default).shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    private val badges: Flow<ChatsIndex.Badges> = indexed
        .map { index.badges(System.currentTimeMillis()) }
        .flowOn(Dispatchers.Default)
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    /**
     * #PERF-9 / #FEED-232: the Chats tab's count badge (`chatsBadge`): the
     * nav bar collects it under an open chat; it reads the core's facts (no
     * titles, no previews) and emits only on a change.
     */
    override val chatsBadge: StateFlow<NavBadges.Badge> = badges.map { it.chats }.distinctUntilChanged()
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), NavBadges.NONE)

    private val agentDefinitions = dbFlow.scopedQuery(emptyList()) { it.agentDefinitionDao().observeAll() }
        .map { rows -> rows.map(SessionTree::agentDefinition) }

    /** NEW-2: every member team's agent DEFINITIONS (rail / Settings order);
     *  busy / needs-you off the viewer's own conversation session. */
    override val agents: StateFlow<List<SessionTree.AgentRow>> = combine(
        agentDefinitions,
        sessions,
        screenUserId,
    ) { defs, s, me ->
        SessionTree.listAgents(defs, s, teamId = null, me = me)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private val _view = MutableStateFlow(Chats.ChatListView.List)
    /** #EXP-1388: the chats, or the Archived page (its own pushed route). */
    val view: StateFlow<Chats.ChatListView> = _view

    override fun setView(view: Chats.ChatListView) {
        _view.value = view
    }

    /** The list's clock: the time labels re-read once a minute. */
    private val minuteClock: Flow<Long> = flow {
        while (true) {
            emit(System.currentTimeMillis())
            delay(60_000)
        }
    }

    /** #FEED-191 (needs-you.json): every plan and question waiting on
     *  the viewer, ONE read over every member team and the Assistant's home
     *  ([needsYouRead]): the list, its entry and the team rows alike. */
    override val needsYou: StateFlow<NeedsYouRead> = combine(
        inputs,
        agentDefinitions,
        dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() },
        combine(screenUserId, minuteClock, ::Pair),
    ) { input, definitions, teamRows, (me, now) ->
        com.exponential.app.domain.perfTrace("ChatsViewModel.needsYou") {
            needsYouRead(
                sessions = input.sessions,
                links = input.links,
                issues = input.issues,
                messages = input.messages,
                definitions = definitions,
                teams = teamRows,
                me = me,
                now = now,
            )
        }
    }.distinctUntilChanged().flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, NeedsYouRead())

    /** Every conversation's `rowBadge` by root session id ([Chats.rowBadges]):
     *  the agent rows, the placed session rows, the dock's Assistant disc. */
    override val rowBadges: StateFlow<Map<String, NavBadges.Badge>> = badges.map { it.rows }
        .distinctUntilChanged().stateIn(viewModelScope, LIST_SHARING, emptyMap())

    /** #EXP-2779 (needs-you.json LIST): THE page's entries: each row with its
     *  ONE full message by id, never a transcript; null = no read yet. While
     *  a changed set of rows is read, the cards already read stay. */
    override val needsYouEntries: StateFlow<List<NeedsYouEntry>?> = combine(
        needsYou.filter { it.ready },
        needsYou.map { read -> read.rows.map { it.messageId }.sorted() }
            .distinctUntilChanged()
            .flatMapLatest { ids ->
                if (ids.isEmpty()) {
                    flowOf(emptySet<String>() to emptyList())
                } else {
                    dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { it.keyedMessages(it.messageDao().observeByIds(ids)) }
                        .map { ids.toSet() to it }
                }
            },
    ) { read, (ids, messages) -> needsYouEntries(read.rows, messages, ids) }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, null)

    /** THE answer path of a listed card (an answer, a decision, a dismiss). */
    override fun answerCard(input: AnswerInput, thing: String, settled: (Boolean) -> Unit) = call(
        if (input.dismissed == true) "dismiss" else "answer",
        onDone = { settled(true) },
        onFailed = { settled(false) },
        thing = "the $thing",
    ) { sessionsApi.answer(it, input) }

    private val teamIds: Flow<List<String>> =
        dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() }.map { rows -> rows.map { it.id } }.distinctUntilChanged()

    /** The cards' `#IDENT` and `@email` pills, over every member team. */
    override val issueRefs: StateFlow<List<IssueRefTarget>> = chatTeamIssueRefsFlow(dbFlow, teamIds)
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    override val members: StateFlow<List<UserEntity>> = teamIds
        .flatMapLatest { ids -> if (ids.isEmpty()) flowOf(emptyList()) else dbFlow.scopedQuery(emptyList()) { it.userDao().observeByTeams(ids) } }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** chats.json `chatList`: the phone list (roots by activity, the preview,
     *  the time, the unread count); #FEED-191: no chips, the screen groups it
     *  under [Chats.chatSections]. */
    override val chatList: StateFlow<Chats.ChatList> = combine(indexed, _view, minuteClock) { _, view, now ->
        com.exponential.app.domain.perfTrace("ChatsViewModel.chatList") {
            index.chats(view, now, Chats.deviceUtcOffsetMinutes(now))
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, Chats.ChatList(emptyList()))

    /** #EXP-1733: every member team's live apps (the dao hides trashed rows). */
    private val teamAppRows: Flow<List<com.exponential.app.data.db.AppEntity>> =
        dbFlow.scopedQuery(emptyList()) { it.appDao().observeAll() }
            .map { rows -> rows.sortedWith(compareBy({ it.name.lowercase() }, { it.id })) }

    private val teamApps: Flow<List<Chats.AppChatInput>> = teamAppRows.map { rows ->
        rows.map { Chats.AppChatInput(appId = it.id, slug = it.slug, name = it.name, icon = it.icon, color = it.color) }
    }

    /** S-3 (chats.json `agentChatRows`): the AGENT rows pinned on top of the
     *  list, [agents] order (the viewer's Assistant first); none on the
     *  Archived page. */
    override val agentRows: StateFlow<List<Chats.AgentChatRow>> = combine(
        combine(agents, inputs) { a, i -> a to i },
        viewerAndMembers,
        _view,
        minuteClock,
        teamAppRows,
    ) { (rows, input), (me, members), view, now, apps ->
        Chats.agentChatRows(
            // #EXP-1849 (chats.json): an app's agent chat IS the app row.
            agents = Chats.sidebarAgents(rows, apps.map { it.agentId }) { it.agentId },
            sessions = input.sessions,
            messages = input.messages,
            reads = input.reads,
            me = me,
            view = view,
            now = SessionTree.nowIso(now),
            utcOffsetMinutes = Chats.deviceUtcOffsetMinutes(now),
            members = members,
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, emptyList())

    /** #EXP-1733 (chats.json `appChatRows`): the APP rows between the Agents
     *  and the sessions, by name; none on the Archived page. */
    override val appRows: StateFlow<List<Chats.AppChatRow>> = combine(
        combine(teamApps, inputs) { a, i -> a to i },
        viewerAndMembers,
        _view,
        minuteClock,
    ) { (apps, input), (me, members), view, now ->
        Chats.appChatRows(
            apps = apps,
            sessions = input.sessions,
            messages = input.messages,
            reads = input.reads,
            me = me,
            view = view,
            now = SessionTree.nowIso(now),
            utcOffsetMinutes = Chats.deviceUtcOffsetMinutes(now),
            members = members,
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, emptyList())

    /** What a chat row's menu needs per root: its status, whether the
     *  viewer may steer it (shared, or the starter) and whether the viewer
     *  started it (with [isOwner], who may delete it). #EDE-98: its title's
     *  marks ([Chats.chatMarks]). */
    data class RootFacts(
        val status: String,
        val canSteer: Boolean,
        val agent: String?,
        val mine: Boolean = false,
        val marks: List<String> = emptyList(),
    )

    override val rootFacts: StateFlow<Map<String, RootFacts>> = combine(sessionRows, screenUserId) { rows, me ->
        rows.filter { it.isRoot }.associate { row ->
            row.id to RootFacts(
                row.status,
                row.shared || (me != null && row.userId == me),
                row.cli,
                mine = me != null && row.userId == me,
                marks = Chats.chatMarks(row.shared, row.sealEpoch),
            )
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, emptyMap())

    /** The teams the viewer owns (a row's delete, the agent menu's settings). */
    override val owned: StateFlow<Set<String>> =
        ownedTeams.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptySet())

    /** #EXP-2109: a row's TEAM MARK by its root, agent or app id; a row
     *  outside the member teams (the viewer's Assistant) has none. */
    override val rowTeams: StateFlow<Map<String, TeamEntity>> = combine(
        sessionRows,
        agentDefinitions,
        teamAppRows,
        dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() },
        screenUserId,
    ) { rows, defs, apps, teamRows, me ->
        val byId = teamRows.associateBy { it.id }
        buildMap {
            rows.forEach { row -> if (row.isRoot) byId[row.teamId]?.let { put(row.id, it) } }
            defs.forEach { def ->
                if (!(def.isAssistant && def.ownerId == me)) byId[def.teamId]?.let { put(def.id, it) }
            }
            apps.forEach { app -> byId[app.teamId]?.let { put(app.id, it) } }
        }
    }.distinctUntilChanged().flowOn(Dispatchers.Default).stateIn(viewModelScope, LIST_SHARING, emptyMap())

    // ── the menus' calls (chats.json MENUS) ─────────────────────────────────

    private val _failure = MutableStateFlow<FailedAction?>(null)
    /** A refused call, raised once as the fixture's toast (`copy.toasts`). */
    override val failure: StateFlow<FailedAction?> = _failure

    override fun clearFailure() {
        _failure.value = null
    }

    private val _notice = MutableStateFlow<String?>(null)
    /** chats.json `copy.toasts.stopNotDelivered` (a stop no device got). */
    override val notice: StateFlow<String?> = _notice

    override fun clearNotice() {
        _notice.value = null
    }

    private fun call(
        verb: String,
        onDone: () -> Unit = {},
        onFailed: () -> Unit = {},
        thing: String = CHAT_THING,
        block: suspend (accountId: String) -> Unit,
    ) {
        viewModelScope.launch {
            try {
                // No account = a refusal like any other (it used to return
                // silently: the confirm closed and nothing happened).
                val accountId = screenAccountId.value ?: throw NoActiveAccount()
                block(accountId)
                onDone()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                // `Couldn't stop the chat` / `Couldn't delete the chat`;
                // a partial Stop / Delete = `{n} of {m} chats couldn't be updated`.
                val partial = t as? PartialSelectionFailure
                _failure.value = FailedAction(
                    verb,
                    thing,
                    trpcErrorMessage(partial?.first ?: t, ""),
                    title = partial?.let { Chats.chatSelectionFailedTitle(it.failed, it.total) },
                )
                onFailed()
            }
        }
    }

    /** Delete = `sessions.delete` (the server ends what is live, then
     *  deletes the tree). S-3: no Stop. */
    fun deleteChat(rootId: String, onDeleted: () -> Unit = {}) =
        call("delete", onDeleted) { sessionsApi.delete(it, rootId) }

    // ── the selection bar's calls (chats.json SELECTION + ARCHIVE) ─────────

    /** One selection action; any refusal = `copy.toasts.selectionFailed`. */
    private fun selectionCall(block: suspend (accountId: String) -> Unit) =
        call(SELECTION_VERB, thing = SELECTION_THING, block = block)

    /** Mark read / unread = `sessions.setRead` (one batch of up to 200). */
    override fun setRead(rootIds: List<String>, read: Boolean) = selectionCall { accountId ->
        rootIds.chunked(SELECTION_BATCH).forEach { sessionsApi.setRead(accountId, it, read) }
    }

    /** Archive / Unarchive = `sessions.setArchived` (per viewer). */
    override fun setArchived(rootIds: List<String>, archived: Boolean) = selectionCall { accountId ->
        rootIds.chunked(SELECTION_BATCH).forEach { sessionsApi.setArchived(accountId, it, archived) }
    }

    /** Delete = `sessions.delete` per chat (after the confirm). */
    override fun deleteChats(rootIds: List<String>) = selectionCall { accountId -> eachChat(rootIds) { sessionsApi.delete(accountId, it) } }

    /** #EXP-2782: every row of this model lives on its own server. */
    override fun accountOf(id: String): String? = screenAccountId.value

    /** Compact / New conversation = the builtin line, sent like a typed one
     *  into the viewer's conversation with [agentId]. */
    override fun sendToAgent(agentId: String, text: String) = call("send", thing = "the message") {
        sender.send(SessionsSendInput.toAgent(agentId, text), screenAccountId.value)
    }

    /** NEW-2: the viewer's chat per agent id (a row opens it); #EXP-1990:
     *  a team agent's group chat. */
    override val conversations: StateFlow<Map<String, String>> = combine(sessions, screenUserId, agentDefinitions) { s, me, defs ->
        SessionTree.conversations(s, me, defs.associate { it.id to it.groupChatId })
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** The member teams, name order — the per-team bands. */
    override val teams: StateFlow<List<TeamEntity>> = dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())
}

/** #FEED-191: THE Needs you rows and each row's team. */
data class NeedsYouRead(
    val rows: List<NeedsYou.Row> = emptyList(),
    /** [rows]' session teams by row id; an Assistant's row's is no member team. */
    val teamOf: Map<String, String> = emptyMap(),
    /** The member teams' ids. */
    val teams: List<String> = emptyList(),
    /** False = no read yet. */
    val ready: Boolean = false,
) {
    /** `needsYouCounts` (nav-badges.json); [installs] = [InstallTrustSnapshot.installs]. */
    fun counts(installs: Int): NavBadges.NeedsYouCounts =
        NavBadges.needsYouCounts(rows.map { teamOf[it.messageId] }, teams, installs)
}

/** [NeedsYou.needsYou] over the synced rows of every member team and the
 *  Assistant's home TOGETHER (the viewer's own sessions in no synced team): an
 *  ask mirrored into the Assistant's chat is one row with its origin. */
internal fun needsYouRead(
    sessions: List<SessionTree.Session>,
    links: List<SessionTree.SessionIssue>,
    issues: List<SessionTree.Issue>,
    messages: List<SessionTree.Message>,
    definitions: List<SessionTree.AgentDefinition>,
    /** The member teams. */
    teams: List<TeamEntity>,
    me: String?,
    now: Long,
): NeedsYouRead {
    val teamById = teams.associateBy { it.id }
    val mine = sessions.filter { it.teamId in teamById || (teamById.isNotEmpty() && it.userId == me) }
    val ids = mine.mapTo(HashSet()) { it.id }
    val titleOf = SessionTree.titler(links, issues, messages)
    val agentNames = definitions.associate { it.id to it.name }
    val sessionsById = sessions.associateBy { it.id }
    val rows = NeedsYou.needsYou(
        now = now,
        me = me,
        sessions = mine.map { session ->
            NeedsYou.SessionInput(
                id = session.id,
                rootId = session.rootId,
                name = session.agentId?.let(agentNames::get) ?: titleOf(session),
                status = session.status,
                agentId = session.agentId,
                userId = session.userId,
            )
        },
        messages = messages.mapNotNull { message ->
            val kind = (message.card?.get("kind") as? JsonPrimitive)?.contentOrNull
            if (message.sessionId !in ids || kind !in WAITING_KINDS) return@mapNotNull null
            NeedsYou.MessageInput(
                id = message.id,
                sessionId = message.sessionId,
                authorSessionId = message.authorSessionId,
                body = message.body,
                createdAt = message.createdAt,
                answeredAt = message.answeredAt,
                card = message.card,
            )
        },
        // #EXP-1990 (needs-you.json): a team agent's group chat counts for every member.
        groupChatIds = definitions.mapNotNull { it.groupChatId?.takeIf { id -> id.isNotEmpty() } },
    )
    return NeedsYouRead(
        rows = rows,
        teamOf = rows.mapNotNull { row -> sessionsById[row.sessionId]?.let { row.messageId to it.teamId } }.toMap(),
        teams = teams.map { it.id },
        ready = true,
    )
}

/** One entry of THE Needs you list (#EXP-2779): a row and its card. */
data class NeedsYouEntry(
    val row: NeedsYou.Row,
    /** Null = not read yet ([loading]), or not readable here (a private
     *  mirror, a locked card). */
    val ask: DecisionAsk?,
    val loading: Boolean = false,
    /** The step the card opens on (the specimen's). */
    val initialStep: Int = 0,
)

/** [rows] with their full cards out of [messages] ([read] = the ids that read
 *  asked for). A card already answered (its digest lags) is no entry. */
internal fun needsYouEntries(
    rows: List<NeedsYou.Row>,
    messages: List<SessionTree.Message>,
    read: Set<String>,
): List<NeedsYouEntry> {
    val byId = messages.associateBy { it.id }
    return rows.mapNotNull { row ->
        val message = byId[row.messageId]
            ?: return@mapNotNull NeedsYouEntry(row, ask = null, loading = row.messageId !in read)
        if (message.answeredAt != null) return@mapNotNull null
        val card = if (message.locked == null) SessionTree.askRow(message) else null
        NeedsYouEntry(row, waitingDecisionAsks(listOfNotNull(card)) { row.chat }.firstOrNull())
    }
}

/** The digests' card kinds a person acts on. */
private val WAITING_KINDS = Chats.WAITING_CARD_KINDS

/** The thing every chat menu call names (`Couldn't stop the chat`). */
internal const val CHAT_THING = "the chat"

/** #EXP-1388 `copy.toasts.selectionFailed` = `Couldn't update every chat`. */
internal const val SELECTION_VERB = "update"
internal const val SELECTION_THING = "every chat"

/** `sessions.setRead` / `setArchived` take up to 200 ids per call. */
private const val SELECTION_BATCH = 200

/** NEW-41: the PR glyph a Chats-tab row's lead wears (web `rowLead`). */
enum class ChatRowPrLead { Open, Merged }

/** NEW-41 (web `rowLead`): `prs.some(open)` → emerald, else
 *  `prs.some(merged)` → violet, else none. */
fun chatRowPrLead(states: List<String>): ChatRowPrLead? = when {
    states.any { it == DomainContract.prStateOpen } -> ChatRowPrLead.Open
    states.any { it == DomainContract.prStateMerged } -> ChatRowPrLead.Merged
    else -> null
}
