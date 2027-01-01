package com.exponential.app.ui.gettingstarted

import com.exponential.app.domain.listed
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.data.api.IntegrationsApi
import com.exponential.app.data.api.RepositoriesApi
import com.exponential.app.domain.RunnerSettings
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.keyedMessages
import com.exponential.app.data.db.observeFirstTitleRowsByRoot
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.pendingInvites
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

/**
 * The getting-started checklist's signals for the SELECTED team (EXP-698 r5,
 * Mechanism B). Everything but the GitHub install is already on the device —
 * the mobile clients sync devices, boards, coding sessions, actions, members
 * and invites — so the whole checklist derives off Room and stays live while
 * the user works through it. The GitHub status is a one-shot tRPC query, since
 * installations are server-only (never a synced shape); it is re-read whenever
 * the account or the team changes.
 *
 * The state rules themselves live in `GettingStartedModel.kt`, locked to
 * `getting-started.json` (EXP-1270).
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class GettingStartedViewModel @Inject constructor(
    savedStateHandle: androidx.lifecycle.SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val integrationsApi: IntegrationsApi,
    private val repositoriesApi: RepositoriesApi,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)
    /** #EXP-2782: the viewer's instanceUrl on this screen's server. */
    private val screenInstanceUrl: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenInstanceUrl(auth, screenAccountId)


    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** #EXP-2109: the team this screen shows ([screenTeamFlow]; no active team). */
    private val screenTeam: StateFlow<String?> =
        screenTeamFlow(dbFlow, savedStateHandle)
            .stateIn(viewModelScope, SharingStarted.Eagerly, savedStateHandle.get<String>(ARG_TEAM))

    /**
     * The GitHub install status TAGGED with the team it was read for; null
     * until the first read lands. Tagged rather than reset from the fetch
     * coroutine: a team switch has to invalidate the previous team's answer in
     * the SAME emission that changes the team, or the checklist renders one
     * team's status against another team's rows for a frame or two.
     */
    private val _githubStatus = MutableStateFlow<Pair<String, Boolean>?>(null)

    /** #EXP-2175 (`push`): `repositories.hasCode` TAGGED with its team, like
     *  [_githubStatus]; re-asked by [refreshHasCode] (the screen re-appears or
     *  the app comes back to the foreground: the push happens in a terminal). */
    private val _hasCode = MutableStateFlow<Pair<String, Boolean>?>(null)
    private val hasCodeTick = MutableStateFlow(0)

    /** Re-ask `repositories.hasCode` (until it answers yes). */
    fun refreshHasCode() {
        hasCodeTick.value += 1
    }

    /** Every synced device row (own or shared with the team). */
    private val allDevices = dbFlow.scopedQuery(emptyList()) { it.deviceDao().observeAll() }

    /** Own machines by kind — the devices shape already carries only rows the
     *  caller may see, but `shared_team_ids` puts teammates' servers in it too. */
    private val ownDevices = combine(
        allDevices,
        screenUserId,
    ) { devices, userId ->
        if (userId == null) emptyList() else devices.listed().filter { it.userId == userId }
    }

    private val boards = teamScoped(emptyList()) { db, teamId ->
        db.boardDao().observeByTeam(teamId)
    }

    /** #EXP-2973: the team's first root chat (an agent's own conversation and
     *  an app's editor are none). */
    private val firstSession = teamScoped<SessionEntity?>(null) { db, teamId ->
        db.sessionDao().observeByTeam(teamId).map { rows ->
            rows.firstOrNull { it.parentId == null && it.agentId == null && it.appId == null }
        }
    }.distinctUntilChanged()

    /** #EXP-2973: the team's first issue. */
    private val firstIssue = teamScoped<IssueEntity?>(null) { db, teamId ->
        db.issueDao().observeFirstByTeam(teamId)
    }.distinctUntilChanged()
    /** #EXP-2175: the team's repositories (hosted or linked), sidebar order. */
    private val repositories = teamScoped(emptyList()) { db, teamId ->
        db.repositoryDao().observeByTeam(teamId)
    }
    private val hasGreenRun = teamScoped(false) { db, teamId ->
        db.ciRunDao().observeHasSuccess(teamId)
    }
    private val teamSlug = teamScoped<String?>(null) { db, teamId ->
        db.teamDao().observeById(teamId).map { it?.slug }
    }
    private val members = teamScoped(emptyList()) { db, teamId ->
        db.teamMemberDao().observeByTeam(teamId)
    }
    private val invites = teamScoped(emptyList()) { db, teamId ->
        db.teamInviteDao().observeByTeam(teamId)
    }

    /**
     * The owner-gated step (invite) needs the caller's role in that
     * team — the same resolution `TeamPermissions` performs, off the same
     * member rows.
     */
    private val isOwner = combine(members, screenUserId) { rows, userId ->
        userId != null && rows.firstOrNull { it.userId == userId }?.role == "owner"
    }

    /** #EXP-2175: repository, runner and green-run signals. */
    private val ciSignals = combine(
        repositories,
        allDevices,
        hasGreenRun,
    ) { repos, devices, green ->
        Triple(
            repos.isNotEmpty(),
            devices.listed().any { RunnerSettings.parse(it.runner)?.enabled == true },
            green,
        )
    }

    private val signals = combine(
        ownDevices,
        boards,
        combine(firstSession, firstIssue) { session, issue -> (session != null) to (issue != null) }.distinctUntilChanged(),
        // "Any open invite" = pending (unaccepted AND unexpired): a revoked or
        // lapsed link must not tick the step (EXP-630 keeps revoked rows).
        combine(members, invites) { memberRows, inviteRows ->
            memberRows.size > 1 || pendingInvites(inviteRows).isNotEmpty()
        },
        ciSignals,
    ) { devices, boardRows, (hasSession, hasIssue), invitedTeam, (hasRepository, hasRunner, green) ->
        // The MCP and widget steps never render on phones (`phones: false`),
        // so their signals stay false here.
        GettingStartedSignals(
            hasBoard = boardRows.isNotEmpty(),
            hasRepository = hasRepository,
            hasRunner = hasRunner,
            hasGreenRun = green,
            hasDesktopDevice = devices.any { com.exponential.app.domain.DesktopApp.isOnRow(it.kind, it.caps) },
            hasServerDevice = devices.any { it.kind == "server" },
            hasIssue = hasIssue,
            hasCodingSession = hasSession,
            hasInvitedTeam = invitedTeam,
        )
    }

    /** #EXP-2973: what the work row shows and opens. */
    data class WorkItem(val kind: GettingStartedWork, val id: String, val title: String)

    /** THE session title (`SessionTree.sessionTitle`) of the first chat. */
    private val sessionWork: Flow<WorkItem?> = combine(dbFlow, firstSession) { db, row -> db to row }
        .flatMapLatest { (db, row) ->
            if (db == null || row == null) return@flatMapLatest flowOf(null)
            val rootId = row.rootId.ifEmpty { row.id }
            db.sessionIssueDao().observeByRoot(rootId).flatMapLatest { links ->
                combine(
                    db.issueDao().observeByIds(links.map { it.issueId }.distinct()),
                    db.keyedMessages(db.messageDao().observeFirstTitleRowsByRoot(rootId)),
                ) { issues, messages ->
                    WorkItem(
                        GettingStartedWork.Session,
                        row.id,
                        SessionTree.sessionTitle(
                            SessionTree.session(row),
                            links.map(SessionTree::sessionIssue),
                            issues.map { SessionTree.issue(it) },
                            messages,
                        ),
                    )
                }
            }
        }

    val work: StateFlow<WorkItem?> = combine(sessionWork, firstIssue) { session, issue ->
        session ?: issue?.let { WorkItem(GettingStartedWork.Issue, it.id, it.title) }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The board New issue opens on (the team's first). */
    val firstBoardId: StateFlow<String?> = boards
        .map { it.firstOrNull()?.id }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** Whether the team has a board yet — the Agent home shows the block until it does. */
    val hasBoard: StateFlow<Boolean?> = boards
        .map<List<*>, Boolean?> { it.isNotEmpty() }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    val state: StateFlow<GettingStartedState> = combine(
        signals,
        _githubStatus,
        _hasCode,
        isOwner,
        screenTeam,
    ) { base, status, code, owner, teamId ->
        // The answers only count for the team they were read for.
        val github = status?.takeIf { it.first == teamId }?.second
        val hasCode = code?.takeIf { it.first == teamId }?.second
        // Until every signal has resolved the checklist renders NOTHING (web
        // renders its entries neutral for the same reason): deriving against a
        // not-yet-known GitHub status would show "Connect GitHub" with a live
        // pill and a wrong done/total, then flip both a moment later.
        if (teamId == null || github == null || hasCode == null) {
            GettingStartedState(loading = true)
        } else {
            GettingStartedState(
                model = GettingStarted.derive(
                    base.copy(githubInstalled = github, hasPushedCode = hasCode),
                    GettingStartedPermissions(canManageMembers = owner, canManageWidgets = owner),
                    GettingStartedPlatform.Phone,
                ),
                loading = false,
            )
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), GettingStartedState())

    init {
        viewModelScope.launch {
            combine(screenAccountId, screenTeam) { accountId, teamId ->
                accountId to teamId
            }.distinctUntilChanged().collectLatest { (accountId, teamId) ->
                if (accountId == null || teamId == null) return@collectLatest
                // A failed status read is not an error the checklist can act
                // on — it just means "not connected as far as we can tell".
                val installed = runCatching {
                    integrationsApi.githubStatus(accountId, teamId).installed
                }.getOrDefault(false)
                _githubStatus.value = teamId to installed
            }
        }
        viewModelScope.launch {
            combine(
                screenAccountId,
                screenTeam,
                hasCodeTick,
                // A new repository re-asks too (web: the repo count).
                repositories.map { it.size }.distinctUntilChanged(),
            ) { accountId, teamId, _, _ -> accountId to teamId }
                .collectLatest { (accountId, teamId) ->
                    if (accountId == null || teamId == null) return@collectLatest
                    // A yes stays a yes: code never leaves a repository.
                    if (_hasCode.value == (teamId to true)) return@collectLatest
                    // A failed read means "no code as far as we can tell".
                    val hasCode = runCatching { repositoriesApi.hasCode(accountId, teamId) }
                        .onFailure { if (it is kotlinx.coroutines.CancellationException) throw it }
                        .getOrDefault(false)
                    _hasCode.value = teamId to hasCode
                }
        }
    }

    /**
     * #EXP-2175 (`push`): the Push your code sheet's commands for the team's
     * first HOSTED (`ecode`) repository in sidebar order and its default
     * branch; null while the team has none (the step opens New repository
     * then).
     */
    val pushCommands: StateFlow<String?> = combine(teamSlug, repositories) { slug, repos ->
        val repo = repos.firstOrNull { it.provider == "ecode" }
        if (slug == null || repo == null) {
            null
        } else {
            pushCommands(slug, repo.fullName, repo.defaultBranchOverride ?: repo.defaultBranch)
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The `EXP_INSTANCE` the server install one-liner points at. */
    val instanceOrigin: StateFlow<String?> = screenInstanceUrl
        .map { it?.trimEnd('/') }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The team, for the create-board action's target. */
    val selectedTeamId: StateFlow<String?> = screenTeam

    private fun <T> teamScoped(empty: T, query: (ExponentialDatabase, String) -> Flow<T>): Flow<T> =
        combine(dbFlow, screenTeam) { db, teamId -> db to teamId }
            .flatMapLatest { (db, teamId) ->
                if (db == null || teamId == null) flowOf(empty) else query(db, teamId)
            }
}
