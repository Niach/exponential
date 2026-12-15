package com.exponential.app.ui.session

import com.exponential.app.domain.CloudDevice
import kotlinx.coroutines.flow.shareIn
import com.exponential.app.data.db.observeCardRowsBySession
import com.exponential.app.data.db.observeFirstTitleRowsByRoot
import com.exponential.app.domain.ComposerSend
import com.exponential.app.domain.ComposerDraft
import com.exponential.app.data.composer.ComposerDraftBinding
import com.exponential.app.data.composer.ComposerDrafts
import com.exponential.app.domain.Chats
import android.net.Uri
import android.os.SystemClock
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.api.AgentAccount
import com.exponential.app.data.api.AgentUsage
import com.exponential.app.data.api.DeviceLaunchDefaults
import com.exponential.app.data.api.DevicesApi
import com.exponential.app.data.api.IssueImagesApi
import com.exponential.app.data.api.IssuesApi
import com.exponential.app.data.api.SessionsSendInput
import com.exponential.app.data.api.AnswerInput
import com.exponential.app.data.api.SessionsApi
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.agentUsageRefreshCommand
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.DeviceEntity
import com.exponential.app.data.db.IssueEntity
import com.exponential.app.data.db.MessageEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.SessionIssueEntity
import com.exponential.app.data.db.UserEntity
import com.exponential.app.data.db.ExponentialDatabase
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.keyedMessages
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.data.electric.SyncStats
import com.exponential.app.data.steer.STEER_NO_FEED_INPUTS_MAX
import com.exponential.app.data.steer.SteerConnectionStore
import com.exponential.app.data.steer.SteerInputRow
import com.exponential.app.data.steer.steerNoFeedInputs
import com.exponential.app.data.steer.stopHandingBackQueue
import com.exponential.app.domain.ActivityFeedState
import com.exponential.app.domain.SessionKind
import com.exponential.app.domain.AgentPhase
import com.exponential.app.domain.AgentAccountsRows
import com.exponential.app.domain.AgentUsagePresentation
import com.exponential.app.domain.ContextSegment
import com.exponential.app.domain.DeviceFreshness
import com.exponential.app.domain.DeviceLiveness
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.HistoryState
import com.exponential.app.domain.PendingAttachment
import com.exponential.app.domain.QueuedMessage
import com.exponential.app.domain.AskDock
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.SessionAccountOption
import com.exponential.app.domain.SessionAccountSwitch
import com.exponential.app.domain.SessionConfigState
import com.exponential.app.domain.SessionDevicePresentation
import com.exponential.app.domain.SessionDeviceMove
import com.exponential.app.domain.SessionDeviceMoveRow
import com.exponential.app.domain.SessionUsageState
import com.exponential.app.domain.SlashCommand
import com.exponential.app.domain.SlashCommands
import com.exponential.app.domain.toSteerDevice
import com.exponential.app.domain.parseLaunchDefaults
import com.exponential.app.domain.resolveSessionDevice
import com.exponential.app.ui.markdown.AttachmentDims
import com.exponential.app.ui.steer.steerDeviceFlow
import com.exponential.app.ui.markdown.IssueRefTarget
import com.exponential.app.ui.markdown.MentionMember
import dagger.assisted.Assisted
import dagger.assisted.AssistedFactory
import dagger.assisted.AssistedInject
import dagger.hilt.android.lifecycle.HiltViewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.transformLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers

// EXP-554: the steer composer's own PendingSteerImage became the shared
// `PendingAttachment` (domain/PendingAttachment.kt), which the comment
// composers use too — same upload-on-send, uploadedId-stamped semantics.

/**
 * EXP-849 phase 3: the account-switch context of ONE live run — everything the
 * gate needs except the turn slot, which the screen already holds. Empty
 * options = the machine reported no login for the run's agent, so there is
 * nothing to switch between and the rows do not render.
 */
data class SessionAccountSwitchState(
    val options: List<SessionAccountOption> = emptyList(),
    val agent: String? = null,
    val mine: Boolean = false,
    val sessionEnded: Boolean = false,
    val deviceOnline: Boolean = false,
    val deviceLabel: String = "",
    /** EXP-909: the run's own `agent_account`, when the row carries one. */
    val currentAccount: String? = null,
) {
    /**
     * Why [option] cannot be switched to right now, or null when it can — the
     * run's half of [SessionAccountSwitch.refusal]; [turnState] is the screen's
     * (EXP-848's live slot, which no flow here holds).
     */
    fun refusal(option: SessionAccountOption, turnState: String): String? =
        SessionAccountSwitch.refusal(
            option = option,
            agent = agent,
            mine = mine,
            sessionEnded = sessionEnded,
            deviceOnline = deviceOnline,
            turnState = turnState,
            currentAccount = currentAccount,
        )

    /**
     * Whether ANY of the machine's logins could take this run right now — what
     * decides if the rate-limit wall offers "Switch account" at all, so the
     * notice never points at a dead end (iOS `canSwitchAnyAccount`).
     */
    fun canSwitchAny(turnState: String): Boolean =
        options.any { refusal(it, turnState) == null }
}

/**
 * EXP-1252: the session composer's Device pin — [SessionDeviceMove]'s rows
 * and gates for ONE session. [visible] false = no pin at all (an agent's
 * conversation); [blockedReason] = the whole pin disabled (can't steer, ended).
 */
data class SessionDeviceMoveState(
    val visible: Boolean = false,
    val blockedReason: String? = null,
    val rows: List<SessionDeviceMoveRow> = emptyList(),
    /** The current device's name. */
    val label: String = "",
    val deviceId: String? = null,
)

/**
 * The steer screen's ViewModel — a façade over the app-held SteerConnection
 * (EXP-621). It owns only what is genuinely screen-scoped (the host-device
 * presentation, the linked issue's attachment sizes, a failed kill's banner);
 * the socket, the feed, the pending images and the composer draft belong to
 * the connection, which is why a back-tap no longer throws them away.
 */
@HiltViewModel(assistedFactory = AgentSessionViewModel.Factory::class)
class AgentSessionViewModel @AssistedInject constructor(
    /** EXP-893: assisted, not a nav argument — the Work screen acquires one
     *  of these PER SHOWN RUN (`hiltViewModel(key = "session:$id")`), so the
     *  run on show can change under one route. */
    @Assisted val codingSessionId: String,
    holder: DatabaseHolder,
    private val auth: AuthRepository,
    private val issuesApi: IssuesApi,
    private val sessionsApi: SessionsApi,
    private val devicesApi: DevicesApi,
    private val mcpServersApi: com.exponential.app.data.api.McpServersApi,
    private val issueImagesApi: IssueImagesApi,
    private val promptsApi: com.exponential.app.data.api.PromptsApi,
    // #EXP-2370: the Exponential AI account's weekly figures (weekly-usage.json).
    private val billingApi: com.exponential.app.data.api.BillingApi,
    private val store: SteerConnectionStore,
    stats: SyncStats,
    // #FEED-219: the composer's synced draft.
    composerDrafts: ComposerDrafts,
    // #FEED-237: the persisted session outbox (message-delivery.json).
    private val outbox: com.exponential.app.data.outbox.SessionOutbox,
    // #EDE-130: find in chat's older hits off the account's chat store.
    private val chatStores: com.exponential.app.data.chatstore.ChatStoreManager,
    // #EXP-2744: a child's row (a link, a push) and its tree load on open.
    private val sessionRows: com.exponential.app.data.electric.SessionRows,
) : ViewModel() {

    @AssistedFactory
    interface Factory {
        fun create(codingSessionId: String): AgentSessionViewModel
    }

    private val dbFlow = accountDatabaseFlow(auth, holder)

    /** EXP-920: the account DB the transcript's entity-preview sheets resolve
     *  their refs against ([EntityRefResolver]); scoped like every query here. */
    val accountDb: Flow<ExponentialDatabase?> get() = dbFlow

    /** The live connection for this session — shared with every other screen
     *  that has it open, and released in [onCleared]. */
    private val connection = store.acquire(codingSessionId)

    /** The synced `sessions` row — flips to ended via Electric. Shared from
     *  the connection, which needs it eagerly for its redial loop. */
    val session: StateFlow<SessionEntity?> = connection.session

    init {
        // #EXP-2744: only the roots and the live children sync up front; an
        // ended child (a deep link, a push) and its tree load here.
        viewModelScope.launch {
            val row = sessionRows.ensure(codingSessionId) ?: return@launch
            sessionRows.tree(row.rootId.ifEmpty { row.id })
        }
    }

    /** #EXP-2079 (agent-settings.json `assistant.chatTeams`): the teams the
     *  composer's `/` prompts, `#` issues, `@` members and MCP servers read:
     *  the session's team unless that is the unsynced personal team (the
     *  Assistant's chat), then the turn's teams (the root's Teams pick, else
     *  every synced team). Uploads and sends keep the session's team. */
    val chatTeamIds: StateFlow<List<String>> =
        com.exponential.app.data.chatTeamIdsFlow(
            dbFlow,
            session.map { it?.teamId?.takeIf { id -> id.isNotEmpty() } },
            com.exponential.app.data.rootTeamsPickFlow(dbFlow, session),
        ).flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    /** #EXP-1383 (chats.json `agentHint`): an agent chat ROOT's definition
     *  row, whose `instructions_updated_at` the "Instructions changed" Dock
     *  banner compares with the session's `agent_instructions_at`. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val agentDefinition: StateFlow<com.exponential.app.data.db.AgentDefinitionEntity?> =
        session.map { row -> row?.agentId?.takeIf { row.parentId == null && it.isNotEmpty() } }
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

    // ── #EXP-1715 (composer-menu.json `teamsPick`): the Assistant's Teams pick
    /** The conversation is the viewer's own Assistant's (its root). */
    private val toAssistant: StateFlow<Boolean> =
        combine(agentDefinition, auth.userId) { agent, me -> agent != null && agent.isAssistant && agent.ownerId == me }
            .stateIn(viewModelScope, SharingStarted.Eagerly, false)

    private val _teamsPick = MutableStateFlow<List<String>?>(null)

    fun setTeamsPick(next: List<String>?) {
        val state = teamsPick.value
        _teamsPick.value = state?.own?.let { com.exponential.app.domain.TeamsPick.plainPicked(it, next, state.teams.map { team -> team.id }) } ?: next
    }

    /** The pick's rows + value while the conversation is the viewer's
     *  Assistant's or (#EXP-2122) a plain root the viewer started ([own] = its
     *  team, always in); null anywhere else. Seeded from the root's synced
     *  `scope_team_ids` (a pick made elsewhere re-seeds it). [scope] = the
     *  next send's `scopeTeamIds`, null = the field is left out. */
    data class TeamsPickState(
        val teams: List<com.exponential.app.ui.agent.PickTeam>,
        val picked: List<String>?,
        val own: String? = null,
        val scope: kotlinx.serialization.json.JsonElement? = null,
        /** #EXP-2321: the `Only this team` shortcut's team (the Assistant's =
         *  the screen's: the conversation's team). */
        val current: String? = null,
    )

    /** #EXP-2122: a plain root's own team, for its starter. */
    private val plainRow: Flow<SessionEntity?> = combine(session, auth.userId) { row, me ->
        row?.takeIf {
            it.parentId == null && it.agentId.isNullOrEmpty() && it.appId.isNullOrEmpty() && it.teamId.isNotEmpty() && it.userId == me
        }
    }.distinctUntilChanged()

    val teamsPick: StateFlow<TeamsPickState?> = combine(
        toAssistant,
        plainRow,
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.TeamEntity>()) { it.teamDao().observeAll() },
        _teamsPick,
        session.map { it?.teamId }.distinctUntilChanged(),
    ) { assistant, plain, rows, picked, screenTeam ->
        val teams = com.exponential.app.ui.agent.pickTeams(com.exponential.app.data.crossTeamOrder(rows))
        when {
            assistant -> TeamsPickState(teams, picked, scope = SessionsSendInput.scope(picked), current = screenTeam)
            // A team the viewer left offers no pick.
            plain == null || teams.none { it.id == plain.teamId } -> null
            else -> {
                val pick = com.exponential.app.domain.TeamsPick.plain(plain.teamId, plain.scopeTeamIdList, picked, teams.map { it.id })
                TeamsPickState(teams, pick.shown, plain.teamId, if (pick.changed) SessionsSendInput.scope(pick.scope) else null)
            }
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    init {
        viewModelScope.launch {
            session.map { it?.scopeTeamIdList }.distinctUntilChanged().collect { _teamsPick.value = it }
        }
    }

    /** EXP-656: when our own `devices` shape last completed a poll — presence
     *  derived from an unrefreshed cursor is unknown, never offline. */
    @OptIn(ExperimentalCoroutinesApi::class)
    private val devicesPolledAt: Flow<Long> =
        auth.activeAccountId.flatMapLatest { stats.devicesPolledAt(it) }

    /**
     * EXP-549/550: the session's host machine, joined to its LIVE devices row
     * — the CURRENT label (a rename must land here, not the start-time
     * snapshot) and whether the machine dropped offline. Recomputed on the
     * device ticker, since Room flows only re-emit on writes and the 90s
     * freshness window elapses on its own.
     */
    /** Every synced machine row — the host join and the usage bar read it. */
    private val deviceRows: Flow<List<DeviceEntity>> =
        dbFlow.scopedQuery(emptyList<DeviceEntity>()) { it.deviceDao().observeAll() }

    /** #EXP-2466: the synced cloud_devices rows (a cloud host's state). */
    private val cloudRows: Flow<List<com.exponential.app.data.db.CloudDeviceEntity>> =
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.CloudDeviceEntity>()) { it.cloudDeviceDao().observeAll() }

    val hostDevice: StateFlow<SessionDevicePresentation> = combine(
        session,
        deviceRows,
        DeviceLiveness.ticker(),
        devicesPolledAt,
        cloudRows,
    ) { row, devices, now, polledAt, cloud ->
        if (row == null) {
            SessionDevicePresentation.Unknown
        } else {
            val resolved = resolveSessionDevice(
                row,
                devices,
                now,
                // The stamp is elapsedRealtime, so the window is measured on
                // that clock — not on the wall clock the ticker emits.
                devicesFresh = DeviceFreshness.isTrustworthy(
                    polledAt,
                    SystemClock.elapsedRealtime(),
                ),
            )
            // #EXP-2466 (cloud-device.json `devicePresence`): a cloud host a
            // send wakes (creating, suspended, resetting) is never offline;
            // its presence reads unknown, so nothing pauses or says Offline.
            val hostRowId = devices
                .filter { it.deviceId == row.deviceId }
                .let { m -> (m.firstOrNull { it.userId == row.userId } ?: m.firstOrNull())?.id }
            val cloudRow = cloud.firstOrNull { it.deviceRowId != null && it.deviceRowId == hostRowId && it.state != "deleted" }
            if (cloudRow != null && cloudRow.state != "running" &&
                CloudDevice.devicePresence(false, CloudDevice.CloudPresenceInput(cloudRow.state, cloudRow.queued)).pickable
            ) {
                resolved.copy(online = null)
            } else {
                resolved
            }
        }
    }.flowOn(Dispatchers.Default).stateIn(
        viewModelScope,
        SharingStarted.WhileSubscribed(5_000),
        SessionDevicePresentation.Unknown,
    )

    /**
     * EXP-550: the machine running this session is offline while the session
     * is still supposed to be WORKING — the run is paused (lid closed), not
     * lost and not ended, and it continues when the machine comes back. A row
     * already in review / ended is parked on its own outcome, so its
     * machine's presence says nothing. The relay redial loop is untouched:
     * this only changes what the screen says while it keeps trying.
     */
    val hostDeviceOffline: StateFlow<Boolean> = combine(hostDevice, session) { device, row ->
        device.offline && row != null && row.status == DomainContract.sessionStatusRunning
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /**
     * EXP-909: the synced `devices` row of the machine this run is on — the
     * ONE join the account, usage and switch flows share. They each resolved
     * it separately before, which meant three copies of the same
     * "prefer the row this user wrote" rule that could disagree the moment one
     * was edited. Same rule as [AgentUsagePresentation.sessionUsage].
     */
    private val hostDeviceRow: Flow<DeviceEntity?> = combine(
        session,
        deviceRows,
    ) { row, devices ->
        val deviceId = row?.deviceId?.takeIf { it.isNotBlank() } ?: return@combine null
        val matches = devices.filter { it.deviceId == deviceId }
        matches.firstOrNull { it.userId == row.userId } ?: matches.firstOrNull()
    }.distinctUntilChanged()

    /**
     * …and that row as the composed [SteerDevice] every capability question is
     * asked of (online-ness, `resume-run`). Recomputed on the device ticker, since presence
     * ages out on its own clock with no write to re-emit on.
     */
    private val hostSteerDevice: StateFlow<SteerDevice?> = combine(
        hostDeviceRow,
        DeviceLiveness.ticker(),
        auth.userId,
    ) { device, now, userId ->
        device?.toSteerDevice(now, userId)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** EXP-1334: the host machine reads the per-run `computerUse` flag (the
     *  "+" menu's Computer use row). */
    val hostCanToggleComputerUse: StateFlow<Boolean> = hostSteerDevice
        .map { it?.canToggleComputerUse == true }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** #EXP-2369 (cloud-device.json AT A SESSION): the host's devices ROW id,
     *  the key a cloud_devices row names its device by. */
    val hostDeviceRowId: StateFlow<String?> = hostDeviceRow
        .map { it?.id }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The host device's synced launch defaults — the composer's model pin
     *  falls back to them before the relay names the model in force. */
    val hostLaunchDefaults: StateFlow<DeviceLaunchDefaults?> = hostDeviceRow
        .map { parseLaunchDefaults(it?.launchDefaults) }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-1291: the issues the session's CHAT links (`session_issues` on its
     * ROOT), in the chat's order — the header names what is worked on.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val issues: StateFlow<List<IssueEntity>> = session
        .map { row -> row?.rootId?.takeIf { it.isNotEmpty() } ?: row?.id }
        .distinctUntilChanged()
        .flatMapLatest { rootId ->
            if (rootId == null) {
                flowOf(emptyList())
            } else {
                combine(
                    dbFlow.scopedQuery(emptyList<SessionIssueEntity>()) { it.sessionIssueDao().observeByRoot(rootId) },
                    dbFlow.scopedQuery(emptyList<IssueEntity>()) { it.issueDao().observeAllBrief() },
                ) { links, all ->
                    val byId = all.associateBy { it.id }
                    links.mapNotNull { byId[it.issueId] }
                }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** The chat's first issue (null for an issue-less session). */
    val issue: StateFlow<IssueEntity?> = issues
        .map { it.firstOrNull() }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-688: the host machine's sign-in for the SAME agent — the Usage
     * overlay's header. Same row-resolution rule as
     * [AgentUsagePresentation.sessionUsage]; null whenever the machine never
     * reported an account for it.
     */
    val agentAccount: StateFlow<AgentAccount?> = combine(
        session,
        hostDeviceRow,
    ) { row, device ->
        val agent = SlashCommands.runAgent((row ?: return@combine null).cli)
        AgentUsagePresentation.parseAccounts(device?.agentAccounts)?.get(agent)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-849 phase 3: everything the mid-session account switch gates on,
     * EXCEPT the turn slot (the screen already holds the activity state and
     * passes it into [SessionAccountSwitch.refusal]): the logins the host
     * machine reports for this run's agent, plus whether the run is mine, over,
     * and on a machine that can take the switch.
     *
     * The machine's numbers ride the options, so the rows render their usage
     * bars without a second source. EXP-909: the run's own `agent_account`
     * rides in too, so exactly one option reads as the login the run is ON.
     */
    val accountSwitch: StateFlow<SessionAccountSwitchState> = combine(
        session,
        hostDeviceRow,
        hostSteerDevice,
        // `auth.userId` rather than [currentUserId]: the same flow, declared
        // below this one.
        auth.userId,
    ) { row, device, steerDevice, userId ->
        if (row == null) return@combine SessionAccountSwitchState()
        // #EXP-2746: a phone's local agent has no login: nothing to switch
        // (no composer row, no usage-wall switch, no usage-sheet rows).
        if (com.exponential.app.domain.LocalLaunch.isLocalAgent(row.cli)) return@combine SessionAccountSwitchState(agent = row.cli)
        SessionAccountSwitchState(
            options = SessionAccountSwitch.options(
                AgentUsagePresentation.parseAccounts(device?.agentAccounts),
                SlashCommands.runAgent(row.cli),
                row.account,
            ),
            agent = SlashCommands.runAgent(row.cli),
            // A teammate's run is never steerable (EXP-312) and its account is
            // not this user's to change; the machine must be one we may drive.
            mine = userId != null && row.userId == userId,
            sessionEnded = row.isEnded,
            deviceOnline = steerDevice?.online == true,
            deviceLabel = steerDevice?.deviceLabel?.takeIf { it.isNotBlank() }
                ?: row.deviceId,
            currentAccount = row.account,
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SessionAccountSwitchState())

    /**
     * EXP-1252: the Device pin's rows — THE launch composer's machines for the
     * session's team (own + shared into it, offline rows included so they can
     * say why), each with its [SessionDeviceMove] refusal.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val deviceMove: StateFlow<SessionDeviceMoveState> = combine(
        session,
        // #EXP-2079: the Assistant's conversation lists its member's OWN
        // machines (its personal team is shared with no device).
        steerDeviceFlow(dbFlow, com.exponential.app.ui.steer.sessionDeviceTeamFlow(dbFlow, session, auth.userId), auth.userId),
        auth.userId,
        // #EXP-1541: a session under this row (the queued-root exception needs none).
        session.map { it?.id }.distinctUntilChanged().flatMapLatest { id ->
            if (id == null) {
                flowOf(false)
            } else {
                dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeTreeNoDigest(id) }
                    .map { tree -> tree.any { it.id != id } }
            }
        },
    ) { row, devices, userId, hasSubSessions ->
        if (row == null || !SessionDeviceMove.visible(SessionKind.sessionKindOf(row.agentId), row.appId)) {
            return@combine SessionDeviceMoveState()
        }
        val rows = SessionDeviceMove.rows(
            devices.orEmpty(),
            deviceId = row.deviceId.takeIf { it.isNotEmpty() },
            teamId = row.teamId,
            shared = row.shared,
            cli = row.cli,
            queuedRoot = SessionDeviceMove.queuedRoot(row.status, row.parentId, hasSubSessions),
            starterId = row.userId,
            viewerId = userId,
        )
        SessionDeviceMoveState(
            visible = true,
            blockedReason = SessionDeviceMove.blockedReason(
                canSteer = SessionDeviceMove.canSteer(row.shared, row.userId, userId),
                ended = row.isEnded,
            ),
            rows = rows,
            label = SessionDeviceMove.pinLabel(rows, row.deviceId),
            deviceId = row.deviceId,
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SessionDeviceMoveState())

    /**
     * EXP-484/EXP-909: the rate-limit windows the Usage overlay heads with —
     * the numbers of the login THIS RUN spends, not the machine's ambient one.
     * Resolution order (§1, mirrored ×4 in
     * [SessionAccountSwitch.activeAccountIndex]): the run's synced
     * `agent_account`, else the login the machine's top-level report names,
     * else its active login. Only the ACTIVE login's numbers ever ride the
     * pre-profile `agentUsage[agent]` slot, so that is the fallback exactly
     * when the resolved login is the active one — or when it is UNKNOWN, where
     * guessing the ambient login is the one thing this must not do.
     *
     * Null for a run that is over (the overlay retires with it), for a row
     * with no agent, and for a machine that reported nothing. NOT null for
     * numbers that have aged out: EXP-909 dims stale windows and dates them
     * ([AgentUsagePresentation.usageAge]) rather than hiding them.
     */
    val agentUsage: StateFlow<AgentUsage?> = combine(
        session,
        hostDeviceRow,
        accountSwitch,
    ) { row, device, switch ->
        if (row == null || row.isEnded) return@combine null
        val agent = SlashCommands.runAgent(row.cli)
        val ambient = AgentUsagePresentation.parseUsageMap(device?.agentUsage)?.get(agent)
        val current = switch.options.firstOrNull { it.current } ?: return@combine ambient
        current.usage ?: ambient.takeIf { current.active }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-909: one on-demand usage refresh when the overlay OPENS — the same
     * `agent_usage_refresh` command the Devices page queues, on the run's
     * machine and for the run's own login. Once per open, never a polling
     * loop: the machine answers by re-reporting on its next beat (~30s), which
     * arrives through sync.
     *
     * Refused silently when there is nothing to ask (a teammate's machine, an
     * offline one, a build without the cap) or when the last fetch is still
     * inside the device's own rate-limit floor — the device would answer 429,
     * so asking buys a round trip and nothing else.
     */
    fun refreshRunUsage() {
        val row = session.value ?: return
        val agent = SlashCommands.runAgent(row.cli)
        val deviceId = row.deviceId.takeIf { it.isNotBlank() } ?: return
        val switch = accountSwitch.value
        if (!switch.mine || !switch.deviceOnline) return
        val profileId = switch.options.firstOrNull { it.current }?.profileId
            ?: row.account?.trim()?.takeIf { it.isNotEmpty() }
            ?: return
        if (AgentAccountsRows.refreshAllowedAt(agentUsage.value, System.currentTimeMillis()) != null) {
            return
        }
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            runCatching {
                devicesApi.createCommand(
                    accountId,
                    agentUsageRefreshCommand(deviceId, agent, profileId),
                )
            }
        }
    }

    /**
     * EXP-760 — the run's team issues, newest-first: what resolves the
     * identifiers the agent names in the feed into tappable chips. Scoped to
     * the SESSION's team (a batch / action / chat run has no issue and no
     * board to derive one from), and shaped exactly like
     * IssueDetailViewModel.issueRefCandidates so the chip's status glyph is
     * precomputed here too (EXP-423).
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val issueRefCandidates: StateFlow<List<IssueRefTarget>> =
        // #EXP-2079: the issues of the chat teams, each glyph its own team's.
        com.exponential.app.ui.markdown.chatTeamIssueRefsFlow(dbFlow, chatTeamIds)
        // EXP-1521: filtering + sorting every issue is off the main thread.
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * EXP-892: the steer composer's `#` menu server half — `issues.search`
     * over the RUN's team. Failures degrade to local-only.
     */
    suspend fun searchIssueRefs(query: String): List<IssueRefTarget> {
        val accountId = auth.activeAccountId.value ?: return emptyList()
        val teamIds = chatTeamIds.value.ifEmpty { return emptyList() }
        return try {
            com.exponential.app.ui.markdown.searchChatTeamIssueRefs(issuesApi, accountId, teamIds, query)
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
        com.exponential.app.ui.markdown.issueRefMenuFlow(dbFlow, chatTeamIds.map { it.firstOrNull() })
            .flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), com.exponential.app.ui.markdown.IssueRefMenuPool.EMPTY)

    suspend fun searchIssueRefMenu(query: String): List<IssueRefTarget> =
        com.exponential.app.ui.markdown.searchIssueRefMenu(issuesApi, auth.activeAccountId.value, issueRefMenu.value, query)

    /**
     * EXP-802/EXP-805 — the run team's members, the steer composer's `@`
     * vocabulary. The same lookup the issue screens make
     * (`IssueDetailViewModel.teamUsers`, `db.userDao().observeByTeam`), scoped
     * to the SESSION's team for the same reason [issueRefCandidates] is: a
     * batch, action or chat run has no issue and no board to derive one from.
     * A mention is stored as the plain `@email` the server resolves, so the
     * display name only ever labels the row.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val mentionMembers: StateFlow<List<MentionMember>> = chatTeamIds
        .flatMapLatest { teamIds ->
            if (teamIds.isEmpty()) {
                flowOf(emptyList())
            } else {
                // #EXP-2079: the chat teams' members, one row per person.
                dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeByTeams(teamIds) }
            }
        }
        .map { users -> com.exponential.app.ui.markdown.mentionMembers(users) }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * Probed sizes of the linked issue's attachments (REV2-79) — the feed
     * renders markdown since EXP-440, so an `![](/api/attachments/…)` in
     * narration or a steered message pre-sizes instead of jumping when the
     * bitmap lands. Batch and action runs have no issue: nothing to pre-size.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val attachmentDims: StateFlow<AttachmentDims> = issue
        .map { it?.id }
        .distinctUntilChanged()
        .flatMapLatest { issueId ->
            if (issueId == null) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList()) { it.attachmentDao().observeByIssue(issueId) }
            }
        }
        .map { rows -> AttachmentDims.fromRows(rows) }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), AttachmentDims.Empty)

    val currentUserId: StateFlow<String?> = auth.userId

    /** #FEED-239: the viewer's own synced user row (the own bubbles' avatar). */
    @OptIn(ExperimentalCoroutinesApi::class)
    val viewer: StateFlow<UserEntity?> = combine(chatTeamIds, auth.userId) { teams, me -> teams to me }
        .flatMapLatest { (teamIds, me) ->
            if (teamIds.isEmpty() || me == null) {
                flowOf(null)
            } else {
                dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeByTeams(teamIds) }
                    .map { users -> users.firstOrNull { it.id == me } }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-1990 (transcript-grouping.json MEMBER INPUTS): the session's
     *  team members by id: a teammate's line in a team agent's group chat
     *  sits under THEIR avatar and name. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val teamMembers: StateFlow<Map<String, UserEntity>> = chatTeamIds
        .flatMapLatest { teamIds ->
            if (teamIds.isEmpty()) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<UserEntity>()) { it.userDao().observeByTeams(teamIds) }
            }
        }
        .map { users -> users.associateBy { it.id } }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    // ── The live connection's state, re-exposed unchanged (EXP-621) ─────────

    val phase: StateFlow<AgentPhase> = connection.phase

    /** Whether the socket is up right now — false through the silent 4008
     *  redial, which holds the Live phase on purpose. The composer gates its
     *  send button on it, so a tap is never a silent no-op. */
    val connected: StateFlow<Boolean> = connection.connected

    val activity: StateFlow<ActivityFeedState> = connection.activity

    /** #FEED-327 (steer-enet.json TAIL LIVE): a replay was committed onto the feed. */
    val replayed: StateFlow<Boolean> = connection.replayed

    /** #FEED-327 (steer-enet.json OPEN WAIT): the stored tail is still being read. */
    val tailReading: StateFlow<Boolean> = connection.tailReading

    /**
     * EXP-1521: the composer's slice of [activity]. A working agent re-sends
     * its `turn` slot every couple of seconds (the clock, the tokens,
     * "Writing…"); read whole, every tick recomposed the composer, its field
     * included, which on a phone was a micro-stall mid-word. This emits only
     * when the composer's own inputs change.
     */
    data class ComposerActivity(val turnState: String, val compacting: Boolean, val asking: Boolean)

    val composerActivity: StateFlow<ComposerActivity> = activity
        .map(::composerActivityOf)
        .distinctUntilChanged()
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), composerActivityOf(activity.value))

    /** EXP-1521: the Dock's slice of [activity] (same reason as [composerActivity]). */
    data class DockActivity(
        val feed: List<com.exponential.app.domain.AgentFeedItem>,
        val queue: List<QueuedMessage>,
        val taskList: List<com.exponential.app.domain.TaskListEntry>,
        val backgroundTasks: List<com.exponential.app.domain.BackgroundTask>,
        val rateLimit: com.exponential.app.domain.SessionRateLimitState?,
        val turnState: String,
        val compacting: com.exponential.app.domain.CompactionState?,
    )

    val dockActivity: StateFlow<DockActivity> = activity
        .map(::dockActivityOf)
        .distinctUntilChanged()
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), dockActivityOf(activity.value))

    /** EXP-773: an ENDED run's transcript is fetched from the machine that ran
     *  it — this is that fetch's status. Null on a live run. */
    val history: StateFlow<HistoryState?> = connection.history

    val pendingImages: StateFlow<List<PendingAttachment>> = connection.pendingImages

    /** EXP-1291: a `sessions.send` in flight (uploads included). */
    private val _sending = MutableStateFlow(false)
    val steerSending: StateFlow<Boolean> = _sending

    /** A refused pick (the connection's caps) or a failed upload — the text
     *  and the thumbnails survive, so the send is retryable. */
    private val _uploadError = MutableStateFlow<String?>(null)
    val steerImageError: StateFlow<String?> = combine(_uploadError, connection.steerImageError) { own, relay ->
        own ?: relay
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** A failed `sessions.send` / `sessions.unqueue` — FEED-79: the error
     *  toast `Couldn't send the message`, raised once by the screen. */
    private val _sendError = MutableStateFlow<String?>(null)
    val sendError: StateFlow<String?> = _sendError
    fun clearSendError() {
        _sendError.value = null
    }

    /** A send the composer REFUSED before any call (a slash command with
     *  attachments): the plain toast, raised once by the screen. */
    private val _sendRefusal = MutableStateFlow<String?>(null)
    val sendRefusal: StateFlow<String?> = _sendRefusal
    fun clearSendRefusal() {
        _sendRefusal.value = null
    }

    /**
     * EXP-1323: when the agent's newest message on THIS session landed —
     * the session view re-reads the session as news arrives under the
     * reader (the row never turns bold while it is open).
     */
    val newestAgentMessageAt: StateFlow<String?> = dbFlow
        // Large chats: the newest agent row's stamp straight from the index,
        // never the session's whole transcript (the max it used to fold).
        .scopedQuery<String?>(null) {
            it.messageDao().observeNewestCreatedAt(codingSessionId, DomainContract.messageAuthorKindAgent)
        }
        .distinctUntilChanged()
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * Large chats + #ERR-19: THE session's card rows the quick replies and the
     * tool cards read (`replies`, `plan`, `question`, `surface`), opened ONCE
     * and folded incrementally, shared by both. An Assistant root holds
     * thousands of report / ask / `thread_started` cards: those are never kept,
     * and an unchanged row is never re-read on a write.
     */
    private val cardRows: kotlinx.coroutines.flow.Flow<List<SessionTree.Message>> = dbFlow
        .scopedQuery(emptyList<SessionTree.Message>()) {
            it.messageDao().observeCardRowsBySession(
                codingSessionId,
                setOf(
                    com.exponential.app.domain.DomainContract.messageCardKindReplies,
                    com.exponential.app.domain.DomainContract.messageCardKindPlan,
                    com.exponential.app.domain.DomainContract.messageCardKindQuestion,
                    com.exponential.app.domain.DomainContract.messageCardKindSurface,
                ),
            )
        }
        .shareIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), replay = 1)

    /**
     * EXP-1211: the quick replies above THIS session's composer
     * ([SessionTree.composerReplies] over its synced messages; null = none).
     * The chat's composer reads its ROOT's, the raw view its own.
     */
    val composerReplies: StateFlow<SessionTree.ComposerReplies?> = cardRows
        .map { rows -> SessionTree.composerReplies(codingSessionId, rows) }
        .distinctUntilChanged()
        // EXP-1521: per-message card JSON parsing, off the main thread.
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private val _replyPending = MutableStateFlow(false)
    /** A quick-reply tap or dismiss is in flight: the row is disabled. */
    val replyPending: StateFlow<Boolean> = _replyPending

    /** A refused quick-reply write: `Couldn't send the reply` (or dismiss). */
    private val _replyError = MutableStateFlow<com.exponential.app.ui.components.FailedAction?>(null)
    val replyError: StateFlow<com.exponential.app.ui.components.FailedAction?> = _replyError
    fun clearReplyError() {
        _replyError.value = null
    }

    /** EXP-1211: a tap = `sessions.sendReply` (the text is the next message);
     *  #EXP-1958: a SEALED card's reply leaves sealed ([SessionsApi.sendReply]). */
    fun sendReply(messageId: String, itemId: String) =
        replyCall("send", "the reply") { accountId -> sessionsApi.sendReply(accountId, messageId, itemId) }

    /** EXP-1211: × = `sessions.dismissReplies` (the whole row goes; sealed: its open ids). */
    fun dismissReplies(messageId: String) =
        replyCall("dismiss", "the replies") { accountId -> sessionsApi.dismissReplies(accountId, messageId) }

    private fun replyCall(verb: String, thing: String, call: suspend (accountId: String) -> Unit) {
        if (_replyPending.value) return
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            _replyPending.value = true
            try {
                call(accountId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _replyError.value = com.exponential.app.ui.components.FailedAction(
                    verb,
                    thing,
                    trpcErrorMessage(t, "").ifBlank { null },
                )
            } finally {
                _replyPending.value = false
            }
        }
    }

    /** The session's ROOT id (the chat it belongs to). */
    private val rootId: Flow<String?> = session
        .map { row -> row?.rootId?.takeIf { it.isNotEmpty() } ?: row?.id }
        .distinctUntilChanged()

    /** #EXP-1943 (session-card.json `call`): the tree's CALL sessions; the
     *  live feed draws their reports as their cards (`feedCallSession`). */
    @OptIn(ExperimentalCoroutinesApi::class)
    val treeCalls: StateFlow<List<SessionTree.Session>> = rootId
        .flatMapLatest { root ->
            if (root == null) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeTreeNoDigest(root) }
                    .map { tree ->
                        tree.filter { !it.voiceCall.isNullOrBlank() && it.id != codingSessionId }
                            .map(SessionTree::session)
                            .filter { SessionTree.isCallSession(it) }
                    }
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1943: THIS session is a call session (its view = the call view). */
    val isCall: StateFlow<Boolean> = session
        .map { SessionTree.parseVoiceCall(it?.voiceCall) != null }
        .distinctUntilChanged()
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** #EXP-1943 (`callView`): a call session's own messages (the spoken
     *  turns, the server's lines, the summary replies); empty for any other. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val callMessages: StateFlow<List<SessionTree.Message>> = isCall
        .flatMapLatest { call ->
            if (!call) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<MessageEntity>()) { it.messageDao().observeBySession(codingSessionId) }
                    .map { rows -> rows.map { SessionTree.message(it, codingSessionId) } }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1943: the agent of the chat a call session belongs to (its root's
     *  definition): the call view's subtitle and bubbles. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val callAgent: StateFlow<com.exponential.app.data.db.AgentDefinitionEntity?> = isCall
        .flatMapLatest { call -> if (call) rootId else flowOf(null) }
        .flatMapLatest { root ->
            if (root == null) {
                flowOf(null)
            } else {
                dbFlow.scopedQuery<SessionEntity?>(null) { it.sessionDao().observeById(root) }
                    .map { it?.agentId?.takeIf { id -> id.isNotEmpty() } }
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
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-1291: the header's back row — the CHAT's title — and this
     * session's own name, both THE shared [SessionTree.sessionTitle]
     * (EXP-1341, fixtures/session-title.json; never `Session N`).
     */
    data class Header(val chatTitle: String, val sessionName: String)

    @OptIn(ExperimentalCoroutinesApi::class)
    val header: StateFlow<Header?> = rootId
        .flatMapLatest { root ->
            if (root == null) {
                flowOf(null)
            } else {
                combine(
                    dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeTreeNoDigest(root) },
                    // Large chats: the titles (header / origin) read only the
                    // tree's title rows (session-title.json `firstPrompt`).
                    dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { db ->
                        db.keyedMessages(db.messageDao().observeFirstTitleRowsByRoot(root))
                    },
                    dbFlow.scopedQuery(emptyList<SessionIssueEntity>()) { it.sessionIssueDao().observeByRoot(root) },
                    issues,
                    session,
                ) { tree, messages, links, linked, row ->
                    com.exponential.app.domain.perfTrace("AgentSessionViewModel.header") { headerOf(root, tree, messages, links, linked, row) }
                    // EXP-1522: every message write re-derives the titles over
                    // the whole tree's messages: off the main thread.
                }.flowOn(kotlinx.coroutines.Dispatchers.Default)
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    private fun headerOf(
        root: String,
        tree: List<SessionEntity>,
        messages: List<SessionTree.Message>,
        links: List<SessionIssueEntity>,
        linked: List<com.exponential.app.data.db.IssueEntity>,
        row: SessionEntity?,
    ): Header? {
        val me = row ?: return null
        val sessions = tree.map(SessionTree::session)
        val rootRow = sessions.firstOrNull { it.id == root } ?: SessionTree.session(me)
        val mine = sessions.firstOrNull { it.id == me.id } ?: SessionTree.session(me)
        val titles = SessionTree.sessionTitles(
            listOf(rootRow, mine).distinctBy { it.id },
            links.map(SessionTree::sessionIssue),
            linked.map { SessionTree.issue(it) },
            messages,
        )
        val title = titles.getValue(rootRow.id)
        val name = titles.getValue(mine.id)
        return Header(chatTitle = title, sessionName = name)
    }

    /** S-3: the synced agent definitions by id (the origin link's mark). */
    val agentMarks: StateFlow<Map<String, com.exponential.app.data.db.AgentDefinitionEntity>> =
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() }
            .map { rows -> rows.associateBy { it.id } }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** #VAPP-229 (via-app.json): "via <app>" when an app's tool started this
     *  session and the app resolves against the live synced apps (an unknown
     *  or deleted app = null, no line). */
    @OptIn(ExperimentalCoroutinesApi::class)
    val viaAppCaption: StateFlow<String?> = session
        .map { it?.viaAppId?.takeIf { id -> id.isNotEmpty() } }
        .distinctUntilChanged()
        .flatMapLatest { appId ->
            if (appId == null) {
                flowOf(null)
            } else {
                dbFlow.scopedQuery<com.exponential.app.data.db.AppEntity?>(null) { it.appDao().observeById(appId) }
                    .map { app -> com.exponential.app.domain.viaAppCaption(app?.name) }
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** S-3: the session page's `origin` link ([root] = the target is a
     *  root: it opens as its chat, else as its session view). */
    data class OriginLink(val xref: SessionTree.SessionXref, val root: Boolean)

    /**
     * S-3 (session-chat.json "S-3 INTER-SESSION LINKS"): who started THIS
     * session = the view's `origin` with this session focused: its parent,
     * else (a root) the conversation of the agent that started it; null = a
     * person started it.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val origin: StateFlow<OriginLink?> = rootId
        .flatMapLatest { root ->
            if (root == null) {
                flowOf(null)
            } else {
                combine(
                    dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeTreeNoDigest(root) },
                    dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeAgentsNoDigest() },
                    // Large chats: the titles (header / origin) read only the
                    // tree's title rows (session-title.json `firstPrompt`).
                    dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { db ->
                        db.keyedMessages(db.messageDao().observeFirstTitleRowsByRoot(root))
                    },
                    dbFlow.scopedQuery(emptyList<SessionIssueEntity>()) { it.sessionIssueDao().observeByRoot(root) },
                    issues,
                ) { tree, agentRoots, messages, links, linked ->
                    val rootRow = tree.firstOrNull { it.id == root } ?: return@combine null
                    if (tree.none { it.id == codingSessionId }) return@combine null
                    val starters = rootRow.startedByAgentId?.takeIf { it.isNotEmpty() }?.let { agentId ->
                        agentRoots.filter { it.agentId == agentId && it.userId == rootRow.userId }
                    }.orEmpty()
                    val rows = (tree + starters).distinctBy { it.id }
                    val xref = SessionTree.buildSessionChat(
                        root = SessionTree.session(rootRow),
                        sessions = rows.map(SessionTree::session),
                        sessionIssues = links.map(SessionTree::sessionIssue),
                        issues = linked.map { SessionTree.issue(it) },
                        messages = messages,
                        pullRequests = emptyList(),
                        now = SessionTree.nowIso(),
                        focus = codingSessionId,
                    ).origin ?: return@combine null
                    val target = rows.firstOrNull { it.id == xref.sessionId }
                    OriginLink(xref, root = target != null && target.rootId.ifEmpty { target.id } == target.id)
                }.flowOn(kotlinx.coroutines.Dispatchers.Default)
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * Android 0.14.134 (fixtures/steer-enet.json SENT INPUTS): the session's
     * consumed person inputs, newest [STEER_NO_FEED_INPUTS_MAX] oldest first,
     * drawn as the viewer's bubbles while a no-feed placeholder shows (the
     * brief the claim consumed at once included). Opened like the queue.
     */
    val noFeedInputs: StateFlow<List<com.exponential.app.domain.MessageDelivery.Bubble>> =
        dbFlow.scopedQuery(emptyList<MessageEntity>()) {
            it.messageDao().observeConsumedInputs(codingSessionId, STEER_NO_FEED_INPUTS_MAX)
        }.map { rows ->
            steerNoFeedInputs(rows) { row ->
                SteerInputRow(
                    id = row.id,
                    authorKind = row.authorKind,
                    hasCard = row.card != null && row.card != "null",
                    consumedAt = row.consumedAt,
                    createdAt = row.createdAt,
                )
            }.mapNotNull { row ->
                val opened = com.exponential.app.data.sealed.SealedContent.openMessage(row)
                val text = opened.locked?.let(com.exponential.app.domain.SealedPlaceholder::copy) ?: opened.body
                // #FEED-237 (message-delivery.json): ONE own-bubble
                // mechanism: a consumed input = processed (`read`), drawn
                // like the own tail that follows it.
                text.takeIf { it.isNotBlank() }?.let {
                    com.exponential.app.domain.MessageDelivery.Bubble(
                        key = row.id,
                        text = it,
                        createdAt = row.createdAt,
                        state = com.exponential.app.domain.MessageDelivery.State.Read,
                        stored = true,
                        clientId = null,
                        messageId = row.id,
                        // #EXP-1990: who sent it (a group chat holds every member's inputs).
                        authorId = row.authorId,
                    )
                }
            }
        }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1998 (find-in-chat.json): how many of the session's newest
     *  synced tail messages are loaded; find in chat's landing on an older
     *  one doubles it ([loadOlderSynced]) until the chat closes. */
    private val syncedLimit = MutableStateFlow(com.exponential.app.data.steer.STEER_SYNCED_TAIL_MAX)

    fun loadOlderSynced() = syncedLimit.update { if (it >= Int.MAX_VALUE / 2) it else it * 2 }

    /** #EXP-2061 (find-in-chat.json WHAT IS LOADED): once find in chat held
     *  a query the window reads every synced message (`more` = false) until
     *  the chat closes, so what a landing widened stays drawn. */
    private val findAll = MutableStateFlow(false)

    fun findLoadsAll(on: Boolean) {
        if (on) findAll.value = true
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    private val tailRows: Flow<Pair<Int, List<MessageEntity>>> =
        combine(syncedLimit, findAll) { limit, all -> if (all) FIND_ALL_LIMIT else limit }.distinctUntilChanged().flatMapLatest { limit ->
            dbFlow.scopedQuery(emptyList<MessageEntity>()) { it.messageDao().observeTailMessages(codingSessionId, limit) }
                .map { limit to it }
        }

    /** #EXP-1998: the session's LOADED synced messages, ONE consistent read:
     *  [messages] = its newest card-less agent lines and person inputs
     *  (#EXP-2075: and a person's carded rows), OPENED, oldest first (#FEED-260, steer-enet.json SYNCED TAIL: the
     *  screen picks the ones after its not-live feed, [steerSyncedTail]);
     *  [loaded] = every message id from the oldest of them on, as find in
     *  chat reads them; [more] = the query hit its limit, so older ones
     *  exist unloaded. */
    data class SyncedWindow(
        val messages: List<com.exponential.app.data.steer.SyncedTailMessage>,
        val loaded: List<String>,
        val more: Boolean,
        val oldestAt: String?,
    )

    @OptIn(ExperimentalCoroutinesApi::class)
    val syncedWindow: StateFlow<SyncedWindow> =
        tailRows.map { (limit, rows) ->
            (rows.size >= limit) to rows.map { row ->
                val opened = com.exponential.app.data.sealed.SealedContent.openMessage(row)
                // #EXP-2075: a person's OPENED action card (a locked one = a card, no action).
                val card = opened.cardJson?.let { json ->
                    runCatching { kotlinx.serialization.json.Json.parseToJsonElement(json) as? kotlinx.serialization.json.JsonObject }.getOrNull()
                }
                com.exponential.app.data.steer.SyncedTailMessage(
                    id = row.id,
                    authorKind = row.authorKind,
                    consumedAt = row.consumedAt,
                    createdAt = row.createdAt,
                    createdAtMs = com.exponential.app.domain.WireTimestamps.parseEpochMs(row.createdAt),
                    body = opened.locked?.let(com.exponential.app.domain.SealedPlaceholder::copy) ?: opened.body,
                    authorId = row.authorId,
                    hasCard = card != null || (opened.cardJson != null && opened.cardJson != "null"),
                    action = if (opened.locked == null) com.exponential.app.data.steer.steerTailActionCard(card) else null,
                    authorSessionId = row.authorSessionId,
                )
            }
        }.flatMapLatest { (more, messages) ->
            val oldestAt = messages.firstOrNull()?.createdAt
            dbFlow.scopedQuery(emptyList<String>()) {
                it.messageDao().observeIdsSince(codingSessionId, if (more) oldestAt.orEmpty() else "")
            }.map { ids -> SyncedWindow(messages, ids, more, oldestAt) }
        }
            .flowOn(Dispatchers.Default)
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), SyncedWindow(emptyList(), emptyList(), false, null))

    /** The transcript's person rows of the main lane, as HANDOFF and ECHOED PENDING read them; first = no feed. */
    private val feedEchoes: Flow<Pair<Boolean, List<com.exponential.app.domain.MessageDelivery.Echo>>> = activity.map { state ->
        state.feed.isEmpty() to state.feed.mapNotNull { item ->
            (item as? com.exponential.app.domain.AgentFeedItem.UserMessage)
                ?.takeIf { it.subagentId == null }
                ?.let { com.exponential.app.domain.MessageDelivery.Echo(it.text, it.at) }
        }
    }.distinctUntilChanged()

    /**
     * #EXP-2129 (message-delivery.json ECHOED PENDING): the not-consumed rows
     * the transcript echoes already (a restarted run's, before the device
     * stamps them), off the queue and the loaded window's consumed inputs.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val echoedPending: StateFlow<Set<String>> = combine(
        dbFlow.scopedQuery(emptyList<MessageEntity>()) { it.messageDao().observeQueued(codingSessionId) },
        tailRows,
        feedEchoes,
    ) { queued, (_, window), (_, echoes) ->
        if (queued.isEmpty()) emptySet() else echoedPendingIds(queued, window, echoes)
    }.distinctUntilChanged()
        .flowOn(Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptySet())

    /**
     * #FEED-237 (message-delivery.json): the viewer's OWN bubbles at the
     * transcript's bottom: the consumed rows whose echo has not reached the
     * transcript yet (HANDOFF, reading `read`: no flicker between the row
     * being consumed and its echo appearing), their synced rows the device
     * has not consumed (oldest first), then the kept outbox entries, each
     * with its delivery state. An entry whose synced row arrived drops
     * (`outboxMerge`). Re-evaluated when the rows, the outbox or the
     * transcript's echoes change, and once [MessageDelivery.HANDOFF_MAX_MS]
     * after the newest held row's consumedAt.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val ownTail: StateFlow<List<com.exponential.app.domain.MessageDelivery.Bubble>> = combine(
        auth.userId.flatMapLatest { me ->
            if (me == null) {
                kotlinx.coroutines.flow.flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<MessageEntity>()) { it.messageDao().observeNewestOwn(codingSessionId, me, OWN_ROWS) }
            }
        },
        dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.OutboxEntity>()) { it.outboxDao().observeBySession(codingSessionId) },
        auth.userId,
        // HANDOFF's echoes: the transcript's person rows of the main lane.
        feedEchoes,
    ) { rows, entries, me, (feedEmpty, echoes) ->
        OwnTailInputs(
            me = me,
            entries = entries.mapNotNull { e ->
                val state = com.exponential.app.domain.MessageDelivery.Local.of(e.state) ?: return@mapNotNull null
                com.exponential.app.domain.MessageDelivery.Entry(e.clientId, e.text, e.createdAt, state, e.messageId)
            },
            rows = rows.map { row ->
                // EXP-1459: a row this install cannot open reads the locked copy.
                val opened = com.exponential.app.data.sealed.SealedContent.openMessage(row)
                com.exponential.app.domain.MessageDelivery.Row(
                    id = row.id,
                    authorKind = row.authorKind,
                    authorId = row.authorId,
                    body = opened.locked?.let(com.exponential.app.domain.SealedPlaceholder::copy) ?: opened.body,
                    createdAt = row.createdAt,
                    deliveredAt = row.deliveredAt,
                    consumedAt = row.consumedAt,
                    hasCard = row.card != null && row.card != "null",
                )
            },
            feedEmpty = feedEmpty,
            echoes = echoes,
        )
    }.transformLatest { input ->
        while (true) {
            val now = System.currentTimeMillis()
            val held = com.exponential.app.domain.MessageDelivery.ownHandoff(input.me, now, input.feedEmpty, input.rows, input.echoes)
            val tail = com.exponential.app.domain.MessageDelivery.tail(input.me, input.entries, input.rows, held)
            val account = auth.activeAccountId.value
            if (account != null && tail.drop.isNotEmpty()) outbox.drop(account, tail.drop)
            emit(tail.bubbles)
            // Once the newest held row's hold runs out, evaluate again.
            val expiry = com.exponential.app.domain.MessageDelivery.handoffExpiry(held, input.rows) ?: break
            kotlinx.coroutines.delay(maxOf(1L, expiry - now + 1))
        }
    }.distinctUntilChanged()
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * #EXP-1990 (a team agent's group chat, any shared chat): the TEAMMATES'
     * card-less inputs the device has not consumed yet, oldest first, drawn
     * left under their avatar and name ahead of the viewer's own tail (the
     * web's queued rows); a consumed one is a sent input / the feed's echo.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val teammateTail: StateFlow<List<com.exponential.app.domain.MessageDelivery.Bubble>> = combine(
        dbFlow.scopedQuery(emptyList<MessageEntity>()) { it.messageDao().observeQueued(codingSessionId) },
        auth.userId,
    ) { rows, me -> teammatePending(rows, me) }
        .distinctUntilChanged()
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private data class OwnTailInputs(
        val me: String?,
        val entries: List<com.exponential.app.domain.MessageDelivery.Entry>,
        val rows: List<com.exponential.app.domain.MessageDelivery.Row>,
        val feedEmpty: Boolean,
        val echoes: List<com.exponential.app.domain.MessageDelivery.Echo>,
    )

    /** #FEED-237: a bubble's menu action (message-delivery.json `actionCases`). */
    fun ownBubbleAction(bubble: com.exponential.app.domain.MessageDelivery.Bubble, action: com.exponential.app.domain.MessageDelivery.Action) {
        val account = auth.activeAccountId.value ?: return
        when (action) {
            com.exponential.app.domain.MessageDelivery.Action.Retry -> bubble.clientId?.let { outbox.retry(account, it) }
            com.exponential.app.domain.MessageDelivery.Action.Delete -> bubble.clientId?.let { outbox.delete(account, it) }
            com.exponential.app.domain.MessageDelivery.Action.Cancel -> bubble.messageId?.let { id ->
                viewModelScope.launch {
                    try {
                        sessionsApi.unqueue(account, id)
                        // The row is gone server-side: its entry goes too.
                        bubble.clientId?.let { outbox.delete(account, it) }
                    } catch (t: Throwable) {
                        if (t is CancellationException) throw t
                        _cancelError.value = com.exponential.app.domain.MessageDelivery.Copy.CANCEL_FAILED
                    }
                }
            }
        }
    }

    /** #FEED-237: a refused Cancel sending (CONFLICT: consumed meanwhile). */
    private val _cancelError = MutableStateFlow<String?>(null)
    val cancelError: StateFlow<String?> = _cancelError
    fun clearCancelError() {
        _cancelError.value = null
    }

    /** The composer's typed text — held by the connection, so it survives a
     *  reconnect, a back-tap and a rotation alike. */
    val draft: StateFlow<String> = connection.draft

    // #FEED-219 (composer-draft.json): the connection's draft is the synced
    // `session:<id>` draft, so another device, a relaunch or an evicted
    // connection shows the text again.
    private val draftBinding = ComposerDraftBinding(viewModelScope, composerDrafts, connection.draft, connection::setDraft)

    init {
        viewModelScope.launch {
            combine(auth.activeAccountId, session.map { it?.teamId }.distinctUntilChanged()) { account, teamId ->
                account to teamId
            }.collect { (account, teamId) ->
                draftBinding.bind(account, ComposerDraft.Target(ComposerDraft.Kind.Session, codingSessionId), teamId)
            }
        }
    }

    /**
     * EXP-746: the agent's LIVE configuration behind the composer chips —
     * the options and modes in force, and the commands the agent advertises.
     * Latest-wins state off the activity stream, so a viewer that joins mid-run
     * paints its chips from the replayed snapshot. Null on a PTY run, which
     * publishes none.
     */
    val sessionConfig: StateFlow<SessionConfigState?> = connection.activity
        .map { it.config }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** EXP-746: this run's context window + spend, same latest-wins rule —
     *  the Usage sheet's "Context" block. Null when the engine reports none. */
    val sessionUsage: StateFlow<SessionUsageState?> = connection.activity
        .map { it.usage }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** EXP-1051: how that window is laid out — the device's attribution of
     *  the context it filled before the first turn, the second half of the
     *  Usage sheet's "Context window" block. Null until a device publishes
     *  one: the bar then draws the conversation alone. */
    val sessionContextLayout: StateFlow<List<ContextSegment>?> = connection.activity
        .map { it.contextLayout }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /**
     * EXP-724: the curated slash commands the `/` menu should offer for the
     * CURRENT draft — empty whenever the menu must stay shut. Filtered by the
     * run's own agent (a row with none ran the default one), so the menu never
     * offers a command the desktop could not execute. NEW-2: commands the
     * agent CLI advertises are never merged in (hidden on every platform).
     */
    val slashMatches: StateFlow<List<SlashCommand>> = combine(
        draft,
        session,
    ) { text, row ->
        SlashCommands.matches(
            text,
            SlashCommands.runAgent(row?.cli),
        )
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** NEW-2: the session's team's prompts, the `/` menu's rows after the
     *  builtins (the synced, body-less `prompts`). */
    @OptIn(ExperimentalCoroutinesApi::class)
    private val teamPrompts: Flow<List<com.exponential.app.domain.SlashPrompt>> =
        // #EXP-2079: the chat teams' prompts, team by team.
        com.exponential.app.data.teamByTeamFlow(dbFlow, chatTeamIds) { db, team -> db.promptDao().observeByTeam(team) }
            .map { rows -> rows.map { com.exponential.app.domain.SlashPrompt(it.id, it.name, it.icon) } }

    /** #EXP-1434: the "+" menu's Prompts › rows = the team's prompts in the
     *  `/` menu's order. */
    val promptRows: StateFlow<List<com.exponential.app.domain.SlashPrompt>> =
        teamPrompts.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * NEW-2: THE `/` menu's rows ×4 = the builtins [slashMatches] offers,
     * then the team's prompts whose slash name the draft prefixes
     * ([SlashCommands.candidates]).
     */
    val slashCandidates: StateFlow<List<com.exponential.app.domain.SlashCandidate>> = combine(
        draft,
        session,
        teamPrompts,
    ) { text, row, prompts ->
        SlashCommands.candidates(text, SlashCommands.runAgent(row?.cli), prompts)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-2161: a send the server refused with a reason worth a toast. */
    private val _sendFailure = MutableStateFlow<com.exponential.app.ui.components.FailedAction?>(null)
    val sendFailure: StateFlow<com.exponential.app.ui.components.FailedAction?> = _sendFailure
    fun clearSendFailure() {
        _sendFailure.value = null
    }

    private val _promptFailure = MutableStateFlow<com.exponential.app.ui.components.FailedAction?>(null)
    /** FEED-79: a picked prompt whose body could not load, raised once. */
    val promptFailure: StateFlow<com.exponential.app.ui.components.FailedAction?> = _promptFailure

    fun clearPromptFailure() {
        _promptFailure.value = null
    }

    /** NEW-2: a picked prompt's body (`prompts.get`; the synced row has none)
     *  replaces the draft (the `/` menu: the `/name` it was picked by), never
     *  auto-sent. #EXP-1434: [at] = the + menu's caret/selection: the body
     *  lands THERE instead (composer-menu.json "at the caret"). */
    fun insertPrompt(promptId: String, at: Pair<Int, Int>? = null) {
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            try {
                val body = promptsApi.get(accountId, promptId).body
                val current = draft.value
                if (at == null || at.first < 0) {
                    setDraft(body)
                } else {
                    val start = at.first.coerceIn(0, current.length)
                    val end = at.second.coerceIn(start, current.length)
                    setDraft(current.substring(0, start) + body + current.substring(end))
                }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _promptFailure.value = com.exponential.app.ui.components.FailedAction(
                    "load", "the prompt", trpcErrorMessage(t, ""),
                ) { insertPrompt(promptId, at) }
            }
        }
    }

    /** The catalog command the draft would RUN if sent, if any (EXP-724) — the
     *  screen confirms before sending the ones that discard context; keyed on
     *  the run's agent (#EXP-1792: a cli-less run is claude). */
    fun pendingSlashCommand(): SlashCommand? = SlashCommands.commandFor(
        draft.value,
        SlashCommands.runAgent(session.value?.cli),
    )

    // ── EXP-1334: THE session composer's "+" changes a RUNNING session ──────

    /** The person's live picks, ahead of the synced row (null = the row's).
     *  A row pick (effort, computer use) stays ONLY until the
     *  synced row says it (web parity: the row then follows the agent and
     *  its own `/model`); a DISPATCHER's never
     *  reads back, so its picks stay. `mcpServerIds` has no row column: it is
     *  the read itself, seeded by `sessions.mcpPicks`. */
    data class ConfigurePicks(
        val effort: String? = null,
        val computerUse: Boolean? = null,
        val mcpServerIds: List<String>? = null,
    )

    private val _configurePicks = MutableStateFlow(ConfigurePicks())
    val configurePicks: StateFlow<ConfigurePicks> = _configurePicks

    init {
        // A late sync: whenever the synced row says a pick, the override goes.
        viewModelScope.launch {
            session.filterNotNull().collect { row ->
                _configurePicks.update { it.dropSettledBy(row) }
            }
        }
        // VAPP-169: the session device's presence FLIPS reach the connection
        // (offline → online redials the device-offline ended); unknown is no flip.
        viewModelScope.launch {
            var last: Boolean? = null
            hostDevice.map { it.online }.distinctUntilChanged().collect { online ->
                if (online != null && last != null && online != last) connection.presenceChanged(online)
                if (online != null) last = online
            }
        }
        // #EXP-1703: an away host's live row redials on the device-offline cadence.
        viewModelScope.launch {
            combine(hostDevice, session) { device, row -> device.offline && row != null && !row.isEnded }
                .distinctUntilChanged()
                .collect { offline -> connection.noteHostOffline(offline) }
        }
    }

    private val _configureError = MutableStateFlow<String?>(null)
    /** A refused `sessions.configure` — `Couldn't change the session options`. */
    val configureError: StateFlow<String?> = _configureError

    fun clearConfigureError() {
        _configureError.value = null
    }

    private val _mcpServers = MutableStateFlow<List<com.exponential.app.domain.McpServerOption>>(emptyList())
    /** The chat teams' MCP servers (`mcpServers.list`, fetched once per
     *  team list; #EXP-2079: team by team in order). */
    val mcpServers: StateFlow<List<com.exponential.app.domain.McpServerOption>> = _mcpServers
    private var mcpTeam: List<String>? = null

    /** Fetch the chat teams' MCP servers once (the "+" menu's row) and,
     *  independently, the session's OWN MCP picks (the row's seed). A failed
     *  list releases the latch, so the next call retries. */
    fun loadMcpServers() {
        if (session.value?.teamId.isNullOrEmpty()) return
        val team = chatTeamIds.value.ifEmpty { return }
        if (mcpTeam == team) return
        mcpTeam = team
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: run {
                mcpTeam = null
                return@launch
            }
            val servers = runCatching {
                mcpServersApi.listForTeams(accountId, team) { id -> dbFlow.first()?.teamDao()?.observeById(id)?.first()?.name }
            }
                .onFailure { if (it is CancellationException) throw it }
                .getOrNull()
            if (servers != null) _mcpServers.value = servers else mcpTeam = null
            // The MCP row starts from the session's OWN picks; a failure
            // leaves the row empty (web parity) until a pick.
            if (_configurePicks.value.mcpServerIds != null) return@launch
            val picks = runCatching { sessionsApi.mcpPicks(accountId, codingSessionId) }
                .onFailure { if (it is CancellationException) throw it }
                .getOrNull() ?: return@launch
            if (_configurePicks.value.mcpServerIds == null) {
                _configurePicks.value = _configurePicks.value.copy(mcpServerIds = picks.mcpServerIds)
            }
        }
    }

    // ── #EXP-2772 (composer-context-row.json `design`): the session's design system

    private val _designSystem = MutableStateFlow<com.exponential.app.data.api.SessionDesignSystem?>(null)

    /** `sessions.designSystem` (the pin, else what its first brief will
     *  pin); null = none, not loaded or not readable. */
    val designSystem: StateFlow<com.exponential.app.data.api.SessionDesignSystem?> = _designSystem

    private var designLoaded = false

    /** Fetch it once; a failure releases the latch (the next call retries). */
    fun loadDesignSystem() {
        if (designLoaded) return
        designLoaded = true
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: run {
                designLoaded = false
                return@launch
            }
            runCatching { sessionsApi.designSystem(accountId, codingSessionId) }
                .onFailure { if (it is CancellationException) throw it }
                .onSuccess { _designSystem.value = it }
                .onFailure { designLoaded = false }
        }
    }

    // ── #EXP-1793 (composer-menu.json `mcpPick`): an agent chat's MCP servers ›

    /** The session is an agent chat (a root with an agent): its "+" is the
     *  `agent` surface (web `root.agentId ? agent : session`). */
    val agentChat: StateFlow<Boolean> =
        session.map { row -> row != null && row.parentId == null && !row.agentId.isNullOrEmpty() }
            .distinctUntilChanged()
            .stateIn(viewModelScope, SharingStarted.Eagerly, false)

    /** The person's pick in this composer; null = untouched (the seed). */
    private val _agentMcpPick = MutableStateFlow<List<String>?>(null)

    /** The seed: the conversation's own pick (`sessions.mcpPicks`, the
     *  [configurePicks] read), unreadable = the agent's `mcpServerIds`. */
    private fun agentMcpSeed(): List<String> =
        _configurePicks.value.mcpServerIds ?: agentDefinition.value?.mcpServerIdList.orEmpty()

    /** The agent chat's MCP servers pick as the row shows it: the pick (else
     *  the seed), ids naming a deleted server dropped. */
    val agentMcpServerIds: StateFlow<List<String>> = combine(
        _agentMcpPick,
        _configurePicks.map { it.mcpServerIds }.distinctUntilChanged(),
        agentDefinition,
        _mcpServers,
    ) { picked, sessionSeed, agent, servers ->
        val known = servers.mapTo(HashSet()) { it.id }
        (picked ?: sessionSeed ?: agent?.mcpServerIdList.orEmpty()).filter { it in known }
    }.stateIn(viewModelScope, SharingStarted.Eagerly, emptyList())

    fun toggleAgentMcpServer(id: String) {
        val current = agentMcpServerIds.value
        _agentMcpPick.value = if (id in current) current - id else current + id
    }

    /** What the next send carries: the pick while it differs from the seed
     *  (an empty pick clears), else null (omitted). */
    private fun agentMcpSendPick(): List<String>? {
        if (!agentChat.value || _agentMcpPick.value == null) return null
        val current = agentMcpServerIds.value
        return current.takeIf { it.toSet() != agentMcpSeed().toSet() }
    }

    // ── #FEED-316 (composer-menu.json `computerUsePick`): an agent chat's
    // Computer use = the next send's pick, offered off the conversation's
    // device, seeded from its synced `computer_use`.
    private val agentComputerUsePick = com.exponential.app.ui.agent.AgentComputerUsePick(
        viewModelScope,
        offered = combine(agentChat, hostCanToggleComputerUse) { chat, can -> chat && can },
        seed = session.map { it?.computerUse == true },
        resetKey = flowOf(codingSessionId),
    )
    val agentComputerUse: StateFlow<Boolean> = agentComputerUsePick.on

    fun setAgentComputerUse(value: Boolean) = agentComputerUsePick.set(value)

    /** After a send carried [pick]: it is the seed now. */
    private fun agentMcpSent(pick: List<String>) {
        _configurePicks.update { it.copy(mcpServerIds = pick) }
        _agentMcpPick.value = null
    }

    /** `sessions.configure` with the changed fields; the pick shows at once,
     *  stays until the synced row confirms it (bounded: [CONFIGURE_SYNC_WAIT_MS],
     *  web parity) and rolls back on a refusal. */
    fun configure(change: ConfigurePicks) {
        val previousMcp = _configurePicks.value.mcpServerIds
        _configurePicks.update { it.overriddenBy(change) }
        viewModelScope.launch {
            try {
                val accountId = auth.activeAccountId.value ?: throw IllegalStateException("No active account")
                sessionsApi.configure(
                    accountId,
                    com.exponential.app.data.api.SessionConfigureInput(
                        sessionId = codingSessionId,
                        effort = change.effort,
                        computerUse = change.computerUse,
                        mcpServerIds = change.mcpServerIds,
                    ),
                )
                // The synced row now says it (or the wait ran out: the row is
                // the read either way, as on web).
                withTimeoutOrNull(CONFIGURE_SYNC_WAIT_MS) {
                    session.first { row -> row != null && change.rowPicks().dropSettledBy(row).hasRowPick().not() }
                }
                _configurePicks.update { it.dropSettled(change) }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _configurePicks.update { current ->
                    current.dropSettled(change)
                        .let { if (change.mcpServerIds != null) it.copy(mcpServerIds = previousMcp) else it }
                }
                _configureError.value = trpcErrorMessage(t, "")
            }
        }
    }

    /** A failed [stopSession] call's message — FEED-79: raised as the error
     *  toast once, then [clearKillError]ed. */
    private val _killError = MutableStateFlow<String?>(null)
    val killError: StateFlow<String?> = _killError

    fun clearKillError() {
        _killError.value = null
    }

    /** Revive the connection on attach (EXP-625). A no-op when the socket is
     *  healthy (which, since EXP-621, is the common case on a return visit),
     *  but it redials a dial loop that died while the screen was away, which
     *  no phase-gated entry could. */
    fun ensureConnected() = connection.kick("screen-attach")

    /** Release train 2026-10-23 (N-12 F3): the "Connection lost" banner's
     *  Reconnect (iOS `connect(force: true)`). [ensureConnected] leaves a
     *  stream that closed for good alone; a tap forces a fresh dial loop. */
    fun reconnect() = connection.connect()

    fun setDraft(text: String) = connection.setDraft(text)

    /**
     * EXP-1291: send the composed message as `sessions.send({sessionId})` —
     * the server holds it until the device takes it (an idle session resumes,
     * an ended one continues). #FEED-237 (message-delivery.json): the field,
     * its synced draft (FEED-219) and its files clear AT THE PRESS and the
     * message becomes an outbox bubble at the transcript's bottom; the
     * uploads and the send run on the outbox's app-wide scope (a failure =
     * the bubble's red mark, no toast).
     */
    fun sendDraft() {
        val text = draft.value
        val images = pendingImages.value
        if (text.isBlank() && images.isEmpty()) return
        // A slash command is the WHOLE message: with
        // attachments around it the send refuses, like web — never an
        // ordinary message carrying the command text.
        if (images.isNotEmpty() && pendingSlashCommand() != null) {
            _sendRefusal.value = SlashCommands.COMMAND_WITH_ATTACHMENTS
            return
        }
        val accountId = auth.activeAccountId.value ?: return
        _uploadError.value = null
        // The press: the field and the files leave, the synced draft is deleted.
        connection.settleSend(ComposerSend.Outcome.Sent, text, images)
        draftBinding.discard()
        val mcpPick = agentMcpSendPick()
        val computerUse = agentComputerUsePick.sendKey()
        val move = appMove
        // #EXP-1729: an ended app editor root's Account / Model picks ride
        // its next send (the revive takes them).
        val picks = appPicks?.takeIf { session.value?.isEnded == true }
        val scope = if (toAssistant.value) SessionsSendInput.scope(_teamsPick.value) else teamsPick.value?.scope
        val builder = com.exponential.app.data.outbox.SessionOutbox.Builder(
            input = { body, uploaded ->
                val ids = uploaded.takeIf { it.isNotEmpty() }
                fun SessionsSendInput.withPicks() = if (picks == null) this else copy(account = picks.account, model = picks.model)
                if (move != null) {
                    SessionsSendInput.toApp(move.appId, body, move.deviceId, uploaded).withPicks()
                } else if (picks != null) {
                    SessionsSendInput.message(codingSessionId, body, ids).withPicks()
                } else {
                    // #EXP-1715: every send to the viewer's Assistant carries
                    // its Teams pick (null = every team); #EXP-2122: a plain
                    // root's only once changed.
                    SessionsSendInput.message(codingSessionId, body, ids, scopeTeamIds = scope)
                        .copy(mcpServerIds = mcpPick, computerUse = computerUse)
                }
            },
            onSent = { mcpPick?.let(::agentMcpSent) },
            // #EXP-2161: the failed bubble keeps the text; WHY (the Assistant
            // has no device, member-space.json `copy.noDevice`) is news.
            onFailed = { t ->
                val reason = trpcErrorMessage(t, "")
                if (reason == com.exponential.app.domain.MemberSpace.Copy.NO_DEVICE) {
                    _sendFailure.value = com.exponential.app.ui.components.FailedAction("send", "the message", reason)
                }
            },
        )
        outbox.submit(accountId, codingSessionId, text.trim(), images, builder)
    }

    /** EXP-893: send a command line (`/model opus`) as a plain message
     *  WITHOUT touching the draft — the composer footer's model picker rides
     *  this, so a half-typed message is never clobbered by a pick. */
    fun sendCommand(text: String): Boolean {
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            try {
                sessionsApi.send(accountId, SessionsSendInput.message(codingSessionId, text))
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _sendError.value = trpcErrorMessage(t, "")
            }
        }
        return true
    }

    /** #EXP-2067 (chat-express.json ACTIONS): a press on a genUI surface (a
     *  block or a show card) = ONE person message into this session through
     *  THE send path: the body + THE action card (sealed in a keyed tree). */
    fun sendAction(post: com.exponential.app.domain.ChatExpress.ActionResult.Post) {
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            try {
                sessionsApi.send(accountId, SessionsSendInput.action(codingSessionId, post.body, post.card.toJson()))
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _sendError.value = trpcErrorMessage(t, "")
            }
        }
    }

    /**
     * #EXP-2370 (weekly-usage.json): `billing.weeklyUsage {sessionId}` — the
     * Exponential AI account's weekly figures for this session's composer.
     * Fetched when the Usage sheet opens and once a minute while the session
     * is on screen ([rememberWeeklyUsage]); an error or null = nothing draws.
     */
    private val _weeklyUsageFeed = MutableStateFlow<com.exponential.app.domain.WeeklyUsage.Feed?>(null)
    val weeklyUsageFeed: StateFlow<com.exponential.app.domain.WeeklyUsage.Feed?> = _weeklyUsageFeed
    private var weeklyUsageJob: kotlinx.coroutines.Job? = null

    fun refreshWeeklyUsage() {
        if (weeklyUsageJob?.isActive == true) return
        weeklyUsageJob = viewModelScope.launch {
            val accountId = auth.activeAccountId.value
            _weeklyUsageFeed.value = if (accountId == null) {
                null
            } else {
                try {
                    billingApi.weeklyUsage(accountId, codingSessionId)
                } catch (t: Throwable) {
                    if (t is CancellationException) throw t
                    null
                }
            }
        }
    }

    /** EXP-849: the profile a switch is in flight to (its row spins). */
    private val _switchingAccount = MutableStateFlow<String?>(null)
    val switchingAccount: StateFlow<String?> = _switchingAccount

    /** A failed switch — `Couldn't switch the account`, raised once by the screen. */
    private val _switchError = MutableStateFlow<String?>(null)
    val switchError: StateFlow<String?> = _switchError
    fun clearSwitchError() {
        _switchError.value = null
    }

    /**
     * EXP-849: continue this session on [option]'s login — ONE
     * `sessions.send({sessionId, account})`, no text. The host machine resumes
     * the same row on it between turns; the synced `account` re-marks the
     * current row, so success needs nothing else.
     */
    fun switchAccount(option: SessionAccountOption) {
        if (_switchingAccount.value != null) return
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            _switchingAccount.value = option.profileId
            try {
                sessionsApi.send(
                    accountId,
                    SessionsSendInput.switchAccount(codingSessionId, SessionAccountSwitch.wireAccount(option)),
                )
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _switchError.value = trpcErrorMessage(t, "")
            } finally {
                _switchingAccount.value = null
            }
        }
    }

    /** A failed move — `Couldn't move the session`, raised once by the screen. */
    private val _moveError = MutableStateFlow<String?>(null)
    val moveError: StateFlow<String?> = _moveError
    fun clearMoveError() {
        _moveError.value = null
    }

    /**
     * EXP-1252: [picked] in the Device pin — another device = MOVE the session
     * there, ONE `sessions.send({sessionId, deviceId})`; the current device
     * does nothing. The synced row (a re-targeted queued row, or the ended
     * one) says the rest, so success needs nothing else.
     */
    fun moveToDevice(picked: String) {
        val row = session.value ?: return
        SessionDeviceMove.pick(picked, row.deviceId) ?: return
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            try {
                sessionsApi.send(accountId, SessionsSendInput.moveToDevice(codingSessionId, picked))
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _moveError.value = trpcErrorMessage(t, "")
            }
        }
    }

    /** #FEED-204: an ended app editor root's next send, to another device:
     *  `sessions.send({appId, deviceId})` revives the root there. */
    data class AppMove(val appId: String, val deviceId: String)

    @Volatile
    var appMove: AppMove? = null

    /** #EXP-1729: an ENDED app editor root's Account › / Model › picks
     *  (apps.json `editorHeader`), riding its next send; null = none. */
    data class AppPicks(val account: String?, val model: String?)

    @Volatile
    var appPicks: AppPicks? = null

    /** #NEW-49 / #EXP-2443: a refused Stop waiting (waits.json `copy.stopFailed`). */
    private val _watchError = MutableStateFlow<com.exponential.app.ui.components.FailedAction?>(null)
    val watchError: StateFlow<com.exponential.app.ui.components.FailedAction?> = _watchError
    fun clearWatchError() {
        _watchError.value = null
    }

    /** #EXP-2443: the watch ids stopped optimistically (hidden at once,
     *  restored when the server refuses). */
    private val _stoppedWatches = MutableStateFlow<Set<String>>(emptySet())
    val stoppedWatches: StateFlow<Set<String>> = _stoppedWatches

    /** #NEW-49 / #EXP-2443 (waits.json): Stop waiting = `sessions.unwatch
     *  {sessionId, ids}`, optimistic: the rows leave at once, a failure
     *  brings them back with the failed-action toast. */
    fun unwatch(watchIds: List<String>) {
        if (watchIds.isEmpty()) return
        _stoppedWatches.update { it + watchIds }
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value
            try {
                if (accountId == null) error("Not signed in")
                sessionsApi.unwatch(accountId, codingSessionId, watchIds)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _stoppedWatches.update { it - watchIds.toSet() }
                _watchError.value = com.exponential.app.ui.components.FailedAction(
                    "stop",
                    "waiting",
                    trpcErrorMessage(t, "").ifBlank { null },
                )
            }
        }
    }

    /** #EXP-2443 (waits.json INPUT): the watched subjects the app syncs,
     *  resolved LIVE (the stored label is only the fallback); [prUrls] =
     *  what a PR row opens. */
    data class WaitsSubjects(
        val sessions: List<com.exponential.app.domain.Waits.SessionSubject> = emptyList(),
        val pullRequests: List<com.exponential.app.domain.Waits.PullRequestSubject> = emptyList(),
        val issues: List<com.exponential.app.domain.Waits.IssueSubject> = emptyList(),
        val prUrls: Map<String, String> = emptyMap(),
    )

    private data class WatchedIds(
        val root: String?,
        val teamId: String,
        val sessions: List<String>,
        val pullRequests: List<String>,
        val issues: List<String>,
    )

    @OptIn(ExperimentalCoroutinesApi::class)
    val waitsSubjects: StateFlow<WaitsSubjects> = session
        .map { row ->
            val watching = SessionTree.parseWatching(row?.watching)
            fun ids(vararg kinds: String) = watching.filter { it.kind in kinds }.mapNotNull { it.subjectId }.distinct().sorted()
            WatchedIds(
                root = row?.rootId?.takeIf { it.isNotEmpty() } ?: row?.id,
                teamId = row?.teamId.orEmpty(),
                sessions = ids("session"),
                pullRequests = ids("pr_checks", "pr_closed"),
                issues = ids("issue_status"),
            )
        }
        .distinctUntilChanged()
        .flatMapLatest { w ->
            if (w.sessions.isEmpty() && w.pullRequests.isEmpty() && w.issues.isEmpty()) {
                flowOf(WaitsSubjects())
            } else {
                // #EXP-2744: a watched session may be an ended child: load it by id.
                if (w.sessions.isNotEmpty()) viewModelScope.launch { sessionRows.rows(w.sessions) }
                val sessionsFlow: Flow<List<SessionEntity>> = if (w.sessions.isEmpty()) flowOf(emptyList()) else
                    dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeByIds(w.sessions) }
                val linksFlow: Flow<List<SessionIssueEntity>> = if (w.sessions.isEmpty()) flowOf(emptyList()) else
                    dbFlow.scopedQuery(emptyList<SessionIssueEntity>()) { it.sessionIssueDao().observeBySessions(w.sessions) }
                // The titles' first-prompt rung reads the chat's title rows (a watched child sits in it).
                val messagesFlow: Flow<List<SessionTree.Message>> = if (w.sessions.isEmpty() || w.root == null) flowOf(emptyList()) else
                    dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { db -> db.keyedMessages(db.messageDao().observeFirstTitleRowsByRoot(w.root)) }
                val prsFlow: Flow<List<com.exponential.app.data.db.PullRequestEntity>> = if (w.pullRequests.isEmpty()) flowOf(emptyList()) else
                    dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.PullRequestEntity>()) { it.pullRequestDao().observeByIds(w.pullRequests) }
                val issuesFlow: Flow<List<IssueEntity>> = dbFlow.scopedQuery(emptyList<IssueEntity>()) { it.issueDao().observeAllBrief() }
                // #EXP-2462: every team's statuses: a watched issue resolves against ITS OWN team.
                val statusesFlow: Flow<List<com.exponential.app.data.db.IssueStatusEntity>> = if (w.issues.isEmpty()) flowOf(emptyList()) else
                    dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.IssueStatusEntity>()) { it.issueStatusDao().observeAll() }
                combine(
                    combine(sessionsFlow, linksFlow, messagesFlow) { a, b, c -> Triple(a, b, c) },
                    prsFlow,
                    issuesFlow,
                    statusesFlow,
                ) { (sessions, links, messages), prs, issues, statuses ->
                    waitsSubjectsOf(w, sessions, links, messages, prs, issues, statuses)
                }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), WaitsSubjects())

    private fun waitsSubjectsOf(
        w: WatchedIds,
        sessions: List<SessionEntity>,
        links: List<SessionIssueEntity>,
        messages: List<SessionTree.Message>,
        prs: List<com.exponential.app.data.db.PullRequestEntity>,
        issues: List<IssueEntity>,
        statuses: List<com.exponential.app.data.db.IssueStatusEntity>,
    ): WaitsSubjects {
        val linked = links.map { it.issueId }.toSet()
        val issuesById = issues.filter { it.id in linked || it.id in w.issues }.associateBy { it.id }
        val titles = SessionTree.sessionTitles(
            sessions.map(SessionTree::session),
            links.map(SessionTree::sessionIssue),
            issuesById.values.filter { it.id in linked }.map { SessionTree.issue(it) },
            messages,
        )
        val firstIssue = links.groupBy { it.sessionId }.mapValues { (_, rows) ->
            rows.sortedWith(compareBy({ it.sortOrder }, { it.issueId })).firstNotNullOfOrNull { issuesById[it.issueId]?.identifier }
        }
        val byTeam = statuses.groupBy { it.teamId }.mapValues { (_, rows) -> com.exponential.app.domain.IssueStatusResolver.teamStatuses(rows) }
        return WaitsSubjects(
            sessions = sessions.map { row ->
                val state = when {
                    row.status == DomainContract.sessionStatusEnded -> "ended"
                    row.needsInput -> "needs_input"
                    row.busy -> "working"
                    else -> "idle"
                }
                val since = if (state == "working" || state == "idle") (row.lastTurnAt ?: row.updatedAt.takeIf { it.isNotEmpty() }) else null
                com.exponential.app.domain.Waits.SessionSubject(
                    id = row.id,
                    title = titles[row.id] ?: row.title ?: com.exponential.app.domain.Waits.Copy.SESSION,
                    identifier = firstIssue[row.id],
                    state = state,
                    since = since,
                )
            },
            pullRequests = prs.map { pr ->
                com.exponential.app.domain.Waits.PullRequestSubject(
                    id = pr.id,
                    number = pr.number ?: 0,
                    title = pr.title.orEmpty(),
                    state = pr.state,
                    checks = when (pr.checksState) {
                        DomainContract.prChecksStateNone -> null
                        DomainContract.prChecksStatePending -> "running"
                        else -> pr.checksState
                    },
                )
            },
            issues = w.issues.mapNotNull { id ->
                val issue = issuesById[id] ?: return@mapNotNull null
                // The issue's team = its status row's team (IssueEntity carries no team id), else the watcher's.
                val teamId = statuses.firstOrNull { it.id == issue.statusId }?.teamId ?: w.teamId
                val status = com.exponential.app.domain.IssueStatusResolver.resolve(issue, byTeam[teamId] ?: com.exponential.app.domain.IssueStatusResolver.teamStatuses(emptyList()))
                com.exponential.app.domain.Waits.IssueSubject(
                    id = id,
                    identifier = issue.identifier,
                    title = issue.title,
                    status = status.name,
                    category = status.builtinKey?.wire ?: com.exponential.app.domain.IssueStatus.fromWire(issue.status).wire,
                )
            },
            prUrls = prs.associate { it.id to it.url },
        )
    }

    fun addPendingImage(uri: Uri, bytes: ByteArray, filename: String, mime: String) =
        connection.addPendingImage(uri, bytes, filename, mime)

    fun removePendingImage(index: Int) = connection.removePendingImage(index)

    fun refusePendingAttachment(message: String) = connection.refusePendingAttachment(message)

    fun sendQuestionAnswer(
        questionId: String,
        askId: String?,
        keys: List<String>,
        /** EXP-513: the typed reply for a `freeText` option. */
        text: String? = null,
        /** EXP-588: the picked labels, shown for the step until the desktop
         *  resolves the ask. */
        labels: List<String> = emptyList(),
    ) = connection.sendQuestionAnswer(questionId, askId, keys, text, labels)

    /** EXP-820: reject a plan with feedback — the reject key answers the card,
     *  the text follows as the next message (see the connection). */
    fun answerThenSend(
        questionId: String,
        askId: String?,
        keys: List<String>,
        labels: List<String>,
        text: String,
    ) = connection.answerThenSend(questionId, askId, keys, labels, text)

    /** EXP-790: interrupt the turn in flight — the composer's Stop glyph.
     *  Fire-and-forget; the feed shows the agent stopping. */
    fun interrupt() {
        // EXP-1342: no socket to carry the frame, so `sessions.stop` does it —
        // and [stopSession] hands the queue bar's text back to the composer
        // just as [SteerConnection.interrupt] does over the relay.
        if (connected.value) connection.interrupt() else stopSession()
    }

    /** EXP-861: revoke a message the device is holding for the next turn —
     *  the queue bar's X. Fire-and-forget; the next `queue` event confirms. */
    fun unqueue(id: String) = connection.unqueue(id)

    /** EXP-783: whether the DEVICE still holds transcript below the oldest row
     *  this client has, and the ask that fetches the next page of it. */
    fun canLoadEarlier(): Boolean = connection.canLoadEarlier()

    /** #FEED-327: [SteerConnection.hasOlderTranscript]. */
    fun hasOlderTranscript(): Boolean = connection.hasOlderTranscript()

    fun loadEarlier() {
        connection.loadEarlier()
    }

    /** #EDE-130 (find-in-chat.json): the chat store's hits for [rootId]'s
     *  chat (null = no store), newest first. */
    suspend fun findInStore(rootId: String, query: String): List<com.exponential.app.data.chatstore.StoredChatHit>? =
        chatStores.searchChat(rootId, query, com.exponential.app.domain.FindInChat.HITS_MAX)

    /** #EXP-2021 (find-in-chat.json THE STORE CATCHING UP): ticks when the
     *  chat store takes in rows of the chat [rootId]. */
    fun findStoreTaken(rootId: String): kotlinx.coroutines.flow.Flow<Unit> = chatStores.taken(rootId)

    /** #EDE-130: the running device's `search` frame below [beforeSeq] (#EDE-96). */
    suspend fun findOnDevice(query: String, beforeSeq: Long?): com.exponential.app.data.steer.SteerSearchResult? =
        connection.search(query, beforeSeq)

    /**
     * EXP-1291: Stop = `sessions.stop` — interrupts the current turn; the
     * session stays live and goes idle (every member may stop a SHARED one).
     * A failure surfaces via [killError]. EXP-1342: the queued messages go
     * back into the composer first ([stopHandingBackQueue]), the same
     * hand-back the relay's interrupt does, and come back out on a failure.
     */
    fun stopSession() = sessionCall(Chats.Copy.STOP_TURN_FAILED) { accountId ->
        var delivered = true
        stopHandingBackQueue(connection) { delivered = sessionsApi.stop(accountId, codingSessionId).delivered }
        // chats.json `copy.stopTurn.notDelivered`: the relay reached no device.
        if (!delivered) _killError.value = Chats.Copy.STOP_TURN_NOT_DELIVERED
    }

    /**
     * EXP-1280 / EXP-1398 (ask-dock.json `sessionCardsCases`): this session's
     * own cards a TOOL posted (`session_self` plan / ask / show), oldest
     * first. Each draws inline after the call that posted it; a waiting plan
     * or question also docks. A plan / question has no open relay ask: it
     * answers through `sessions.answer` (the picks + the surface's data
     * model) and the device delivers the answer as the next turn.
     */
    val sessionCards: StateFlow<List<Pair<AskDock.SessionCard, SessionTree.SessionChatRow>>> = cardRows
        .map { rows -> SessionTree.sessionCardRows(rows) }
        .distinctUntilChanged()
        .flowOn(kotlinx.coroutines.Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /**
     * #NEW-146 (elicitation-card.json LIVE): this session's ENGINE-posted
     * elicitation cards (left out of [sessionCards]: their live frame draws
     * them), opened like every card row; a frame of the same `questionId`
     * draws THE card instead of its bare options ([ElicitationFeedCards.rowFor]).
     */
    val elicitationCards: StateFlow<ElicitationFeedCards> = cardRows
        .map { rows ->
            val cards = rows.filter { it.locked == null && com.exponential.app.domain.ElicitationCard.isElicitationCard(it.card) }
            if (cards.isEmpty()) {
                ElicitationFeedCards.None
            } else {
                ElicitationFeedCards(cards, cards.mapNotNull { m -> SessionTree.askRow(m)?.let { m.id to it } }.toMap())
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), ElicitationFeedCards.None)

    /** #EXP-2741: the children whose forwarded asks the feed relays (set by
     *  the screen from its rows). */
    private val relayAskSessions = MutableStateFlow<List<String>>(emptyList())
    fun setRelayAskSessions(ids: List<String>) {
        relayAskSessions.value = ids
    }

    /**
     * #EXP-2741 (transcript-grouping.json ASK INPUTS): this session's `ask`
     * mirrors of those children (what `askOrigin` reads) and the ORIGIN
     * cards they name, loaded by id as the #EXP-1399 escalated cards are.
     */
    @OptIn(ExperimentalCoroutinesApi::class)
    val askOrigins: StateFlow<FeedAskOrigins> = relayAskSessions
        .flatMapLatest { ids ->
            if (ids.isEmpty()) {
                flowOf(emptyList())
            } else {
                dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { db ->
                    db.keyedMessages(db.messageDao().observeAskMirrors(codingSessionId, ids))
                }
            }
        }
        .map { rows -> rows.map { com.exponential.app.domain.TranscriptGrouping.AskMirror(it.id, it.body, it.card, it.createdAt) } }
        .distinctUntilChanged()
        .flatMapLatest { mirrors ->
            val ids = mirrors.mapNotNull { m ->
                (m.card?.get("messageId") as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
            }.distinct().sorted()
            if (ids.isEmpty()) {
                flowOf(FeedAskOrigins.of(mirrors, emptyList()))
            } else {
                dbFlow.scopedQuery(emptyList<SessionTree.Message>()) { db -> db.keyedMessages(db.messageDao().observeByIds(ids)) }
                    .map { origins -> FeedAskOrigins.of(mirrors, origins) }
            }
        }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default)
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), FeedAskOrigins.None)

    /** The plan / question rows of [sessionCards] (the dock's sources). */
    val toolAsks: StateFlow<List<SessionTree.SessionChatRow>> = sessionCards
        .map { cards -> cards.filter { it.first.kind != AskDock.SessionCardKind.Surface }.map { it.second } }
        .distinctUntilChanged()
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** Answer a tool-posted card; [settled] = whether the call went through
     *  (a failure toasts `Couldn't answer the <thing>`). */
    fun answerCard(input: AnswerInput, thing: String, settled: (Boolean) -> Unit) {
        viewModelScope.launch {
            _killError.value = null
            try {
                val accountId = auth.activeAccountId.value
                    ?: throw IllegalStateException("No active account")
                sessionsApi.answer(accountId, input)
                settled(true)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _killError.value = trpcErrorMessage(t, "Couldn't answer the $thing")
                settled(false)
            }
        }
    }

    private fun sessionCall(fallback: String, call: suspend (String) -> Unit) {
        viewModelScope.launch {
            _killError.value = null
            try {
                val accountId = auth.activeAccountId.value
                    ?: throw IllegalStateException("No active account")
                call(accountId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _killError.value = trpcErrorMessage(t, fallback)
            }
        }
    }

    /** Detach from the connection — it keeps streaming for the next visit,
     *  and is dropped only once it has finished and nobody is watching. */
    /** EXP-1323: opening a session view reads it (`sessions.markRead`);
     *  background, so a failure stays silent. */
    fun markRead() {
        viewModelScope.launch {
            val accountId = auth.activeAccountId.value ?: return@launch
            try {
                sessionsApi.markRead(accountId, codingSessionId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
            }
        }
    }

    override fun onCleared() {
        draftBinding.flush()
        store.release(codingSessionId)
        super.onCleared()
    }
}

// ── EXP-1334: the configure picks over the synced row ───────────────────────

/** How long a configure waits (bounded) for its row to sync (web parity). */
internal const val CONFIGURE_SYNC_WAIT_MS = 3_000L

/** The picks with [change]'s set keys laid over them. */
internal fun AgentSessionViewModel.ConfigurePicks.overriddenBy(
    change: AgentSessionViewModel.ConfigurePicks,
) = AgentSessionViewModel.ConfigurePicks(
    effort = change.effort ?: effort,
    computerUse = change.computerUse ?: computerUse,
    mcpServerIds = change.mcpServerIds ?: mcpServerIds,
)

/** The picks the synced row can confirm (everything but the MCP pick). */
internal fun AgentSessionViewModel.ConfigurePicks.rowPicks() = copy(mcpServerIds = null)

/** True while any row-backed pick is set. */
internal fun AgentSessionViewModel.ConfigurePicks.hasRowPick() =
    effort != null || computerUse != null

/** Drops the row-backed overrides [picks] set, unless a later pick replaced
 *  them (web `dropSettled`). The MCP pick is never a row's: it stays. */
internal fun AgentSessionViewModel.ConfigurePicks.dropSettled(
    picks: AgentSessionViewModel.ConfigurePicks,
) = AgentSessionViewModel.ConfigurePicks(
    effort = effort?.takeUnless { it == picks.effort },
    computerUse = computerUse?.takeUnless { it == picks.computerUse },
    mcpServerIds = mcpServerIds,
)

/** Drops every override the synced [row] already says. The row's null effort
 *  is the CLI default, which the picker sends as `""`. */
internal fun AgentSessionViewModel.ConfigurePicks.dropSettledBy(row: SessionEntity) = dropSettled(
    AgentSessionViewModel.ConfigurePicks(
        effort = row.effort.orEmpty(),
        computerUse = row.computerUse,
    ),
)

internal fun composerActivityOf(state: ActivityFeedState) = AgentSessionViewModel.ComposerActivity(
    turnState = state.turnState,
    compacting = state.compacting != null,
    asking = com.exponential.app.domain.activeQuestionIds(state.feed).isNotEmpty(),
)

internal fun dockActivityOf(state: ActivityFeedState) = AgentSessionViewModel.DockActivity(
    feed = state.feed,
    queue = state.queue,
    taskList = state.taskList,
    backgroundTasks = state.backgroundTasks,
    rateLimit = state.rateLimit,
    turnState = state.turnState,
    compacting = state.compacting,
)

/** #FEED-237: how many of the viewer's newest own rows the outbox matches against. */
private const val OWN_ROWS = 100

/** #EXP-2061: the synced window while find in chat reads every message. */
private const val FIND_ALL_LIMIT = Int.MAX_VALUE / 2

/** #EXP-2129: [AgentSessionViewModel.echoedPending] over the session's
 *  unconsumed rows and its newest synced ones (bodies opened here). */
internal fun echoedPendingIds(
    queued: List<MessageEntity>,
    window: List<MessageEntity>,
    echoes: List<com.exponential.app.domain.MessageDelivery.Echo>,
): Set<String> {
    val queuedIds = queued.mapTo(HashSet()) { it.id }
    val rows = (queued + window.filter { it.id !in queuedIds }).map { row ->
        val opened = com.exponential.app.data.sealed.SealedContent.openMessage(row)
        com.exponential.app.domain.MessageDelivery.Row(
            id = row.id,
            authorKind = row.authorKind,
            authorId = row.authorId,
            body = opened.locked?.let(com.exponential.app.domain.SealedPlaceholder::copy) ?: opened.body,
            createdAt = row.createdAt,
            consumedAt = row.consumedAt,
            hasCard = row.card != null && row.card != "null",
        )
    }
    return com.exponential.app.domain.MessageDelivery.echoedPending(rows, echoes).toSet()
}

/** #EXP-1990: [AgentSessionViewModel.teammateTail]'s rule over the session's
 *  unconsumed person rows (bodies opened): another member's card-less,
 *  non-blank ones; a row with no author reads as the viewer's (never drawn
 *  here). */
internal fun teammatePending(rows: List<MessageEntity>, me: String?): List<com.exponential.app.domain.MessageDelivery.Bubble> {
    if (me.isNullOrEmpty()) return emptyList()
    return rows
        .filter { row ->
            val author = row.authorId
            !author.isNullOrEmpty() && author != me && row.consumedAt.isNullOrEmpty() &&
                (row.card == null || row.card == "null") && row.body.isNotBlank()
        }
        .map { row ->
            com.exponential.app.domain.MessageDelivery.Bubble(
                key = "member-row-${row.id}",
                text = row.body,
                createdAt = row.createdAt,
                state = com.exponential.app.domain.MessageDelivery.State.Sending,
                stored = true,
                clientId = null,
                messageId = row.id,
                authorId = row.authorId,
            )
        }
}
