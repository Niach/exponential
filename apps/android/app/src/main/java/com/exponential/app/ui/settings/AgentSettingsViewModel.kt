package com.exponential.app.ui.settings

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.data.api.AgentCreateInput
import com.exponential.app.data.api.AgentsApi
import com.exponential.app.data.api.SteerDevice
import com.exponential.app.data.api.UpdateAgentPatch
import com.exponential.app.data.api.toSkillOption
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.AgentDefinitionEntity
import com.exponential.app.data.db.SessionEntity
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.AgentSettings
import com.exponential.app.domain.AgentTrigger
import com.exponential.app.domain.DomainContract
import com.exponential.app.domain.SessionTree
import com.exponential.app.domain.TriggerWhen
import com.exponential.app.domain.WireTimestamps
import com.exponential.app.domain.parseAgentTriggers
import com.exponential.app.domain.unreadableAgentTriggers
import com.exponential.app.ui.components.FailedAction
import com.exponential.app.ui.steer.steerDeviceFlow
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

/**
 * EXP-1291 / NEW-2: Team settings → Agents (lane AGENTS owns the
 * UI; `agent-settings.json`). ONE model for the list (the selected team's
 * agent DEFINITIONS) and an agent page (`agentId` from the route; null =
 * `New agent`). Agents are managed like boards: owner writes, members read.
 *
 * Writes: `agents.create` ([create]), `agents.update` ([update]),
 * `agents.delete` ([delete]). The Triggers are a WHOLE-ARRAY replace through
 * `agents.update({triggers})` built from the row's readable triggers — until
 * the Electric echo lands, the last write is the base ([triggers]).
 */
@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class AgentSettingsViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val agentsApi: AgentsApi,
    private val teamsApi: com.exponential.app.data.api.TeamsApi,
    private val mcpServersApi: com.exponential.app.data.api.McpServersApi,
    private val uploads: com.exponential.app.data.api.IssueImagesApi,
    @dagger.hilt.android.qualifiers.ApplicationContext private val appContext: android.content.Context,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, savedStateHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)


    /** S-3: the viewer (an Assistant is edited by its owner only). */
    val me: StateFlow<String?> get() = screenUserId

    /** S-3: the Settings Agents group makes sure the viewer has an Assistant. */
    fun ensureAssistant() {
        viewModelScope.launch {
            com.exponential.app.data.api.AssistantEnsurer.ensureForAccount(agentsApi, screenAccountId.value)
        }
    }

    /** The agent definition id (`settings/agent/{agentId}`); null = list / new. */
    val agentId: String? = savedStateHandle.get<String>("agentId")?.takeIf { it.isNotBlank() }

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** #EXP-2109: the team this screen shows ([screenTeamFlow]; no active team). */
    private val screenTeam: StateFlow<String?> =
        screenTeamFlow(dbFlow, savedStateHandle)
            .stateIn(viewModelScope, SharingStarted.Eagerly, savedStateHandle.get<String>(ARG_TEAM))

    /** The team the list shows and a new agent lands in (the page's). */
    val teamId: StateFlow<String?> get() = screenTeam

    private val sessionRows = dbFlow.scopedQuery(emptyList<SessionEntity>()) { it.sessionDao().observeAgents() }
        .map { rows -> rows.map(SessionTree::session) }

    /** The team's agents, rail order ([SessionTree.listAgents]);
     *  null = not read yet (#EXP-1788: skeleton rows, not the empty state). */
    val agents: StateFlow<List<SessionTree.AgentRow>?> = combine(
        dbFlow.scopedQuery(emptyList<AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() },
        sessionRows,
        teamId,
        screenUserId,
        // #FEED-239 (`sidebarAgents`): an app's agent is listed under Apps only.
        combine(
            dbFlow.scopedQuery(emptyList()) { it.teamDao().observeAll() },
            dbFlow.scopedQuery(emptyList()) { it.appDao().observeAll() },
        ) { teams, apps -> teams to apps },
    ) { defs, sessions, team, me, (teams, apps) ->
        // #EXP-1714: `teamIds` brings the viewer's global Assistant along.
        if (team == null) {
            emptyList()
        } else {
            com.exponential.app.domain.Chats.sidebarAgents(
                SessionTree.listAgents(defs.map(SessionTree::agentDefinition), sessions, team, me, teams.map { it.id }),
                apps.map { it.agentId },
            ) { it.agentId }
        }
    }.flowOn(Dispatchers.Default).stateIn<List<SessionTree.AgentRow>?>(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** #EXP-2997 (agent-settings.json `listRow`): what starts an agent and the
     *  device it runs on; null device = none, or not the viewer's to see. */
    data class AgentStart(val triggers: AgentSettings.ListedTriggers, val device: String?)

    /** Each synced agent's [AgentStart], by id. */
    val starts: StateFlow<Map<String, AgentStart>> = combine(
        dbFlow.scopedQuery(emptyList<AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() },
        steerDeviceFlow(dbFlow, teamId, screenUserId),
    ) { defs, devices ->
        val labels = devices.orEmpty().associate { it.deviceId to it.deviceLabel }
        defs.associate { def ->
            def.id to AgentStart(
                AgentSettings.listTriggers(parseAgentTriggers(def.triggers)),
                (def.runnerDefaults.deviceId ?: def.deviceId).ifEmpty { null }?.let(labels::get)?.ifBlank { null },
            )
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyMap())

    /** #EXP-1735: the Lead Assistant row: its options (null id = None) and
     *  value (the lead's member, null = none). #EXP-1788: [known] = false
     *  until `agents.lead` answered (the row stays disabled, like the IDE). */
    data class LeadState(val options: List<Pair<String?, String>>, val value: String?, val known: Boolean = true)

    /** One `agents.lead` answer (null user = no lead). */
    private data class LeadRead(val userId: String?)

    // Bumped after a save so the row re-reads the lead at once.
    private val leadReload = MutableStateFlow(0)

    /**
     * The lead's member (`agents.lead`): the lead row is another member's
     * Assistant, never in the viewer's synced agents. The synced team row
     * carries no `leadAssistantId` on Android, so the read re-runs on the
     * team's `updated_at` (which `agents.setLeadAssistant` bumps), the
     * selection and a save. null = not read yet; a failed read stays
     * unread (disabled, never a false None; web `LeadAssistantRow`).
     */
    private val leadUserId = combine(dbFlow, teamId) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) {
                flowOf<LeadRead?>(null)
            } else {
                db.teamDao().observeById(team).map { it?.updatedAt }.distinctUntilChanged()
                    .combine(leadReload) { stamp, _ -> team to stamp }
                    .mapLatest<Pair<String, String?>, LeadRead?> { (id, stamp) ->
                        if (stamp == null) return@mapLatest null
                        val accountId = screenAccountId.value ?: return@mapLatest null
                        try {
                            LeadRead(agentsApi.lead(accountId, id)?.userId)
                        } catch (t: Throwable) {
                            if (t is CancellationException) throw t
                            null
                        }
                    }
                    .onStart { emit(null) }
            }
        }

    val lead: StateFlow<LeadState> = combine(dbFlow, teamId) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(emptyList()) else db.userDao().observeByTeam(team)
        }
        .combine(leadUserId) { users, leadUser ->
            val options = AgentSettings.Lead.leadOptions(users) {
                AgentSettings.Lead.MemberLike(it.id, com.exponential.app.ui.components.userDisplayName(it, it.id))
            }.map { user ->
                (user?.id) to (user?.let { com.exponential.app.ui.components.userDisplayName(it, it.id) } ?: AgentSettings.Lead.NONE_LABEL)
            }
            LeadState(options, leadUser?.userId, known = leadUser != null)
        }.flowOn(Dispatchers.Default).stateIn(
            viewModelScope,
            SharingStarted.WhileSubscribed(5_000),
            LeadState(listOf(null to AgentSettings.Lead.NONE_LABEL), null, known = false),
        )

    /** #EXP-1735: owner-only `agents.setLeadAssistant` (null = none). */
    fun setLeadAssistant(userId: String?) {
        val team = teamId.value ?: return
        if (!lead.value.known || userId == lead.value.value) return
        write("save", "the lead Assistant") { accountId ->
            agentsApi.setLeadAssistant(accountId, team, userId)
            leadReload.value += 1
        }
    }

    /** #EXP-2593: the Rotation accounts row: the picked names (null = not
     *  read yet, the row stays disabled) and the options. */
    data class RotationState(val picked: List<String>?, val options: List<String>)

    /** The team's picked names, as `teams.getRotationAccounts` answered
     *  (null = unread; a failed read stays unread, never a false "Any"). */
    private val rotationPicked = MutableStateFlow<Pair<String, List<String>>?>(null)

    init {
        viewModelScope.launch {
            teamId.collectLatest { team ->
                rotationPicked.value = null
                val accountId = screenAccountId.value
                if (team == null || accountId == null) return@collectLatest
                try {
                    rotationPicked.value = team to teamsApi.getRotationAccounts(accountId, team)
                } catch (t: Throwable) {
                    if (t is CancellationException) throw t
                }
            }
        }
    }

    val rotation: StateFlow<RotationState> = combine(teamId, rotationPicked, teamDevicesForRotation()) { team, read, devices ->
        val picked = read?.takeIf { it.first == team }?.second
        val reported = devices.orEmpty().flatMap { device ->
            device.agentAccounts.orEmpty().values.flatMap { account ->
                account.profiles.orEmpty().mapNotNull { it.email } + listOfNotNull(account.email)
            }
        }
        RotationState(picked, AgentSettings.RotationAccounts.options(reported, picked.orEmpty()))
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), RotationState(null, emptyList()))

    private fun teamDevicesForRotation() = steerDeviceFlow(dbFlow, teamId, screenUserId)

    /** #EXP-2593: owner-only `teams.update {rotationAccounts}`; the pick
     *  shows at once and a refusal puts the old set back (and toasts). */
    fun setRotationAccounts(next: List<String>) {
        val team = teamId.value ?: return
        val previous = rotationPicked.value?.takeIf { it.first == team } ?: return
        if (previous.second == next) return
        rotationPicked.value = team to next
        _failure.value = null
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            try {
                teamsApi.updateRotationAccounts(accountId, team, next)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (rotationPicked.value?.first == team) rotationPicked.value = previous
                _failure.value = FailedAction("save", "the rotation accounts", trpcErrorMessage(t, ""))
            }
        }
    }

    /**
     * NEW-2: the selected team's Events band (web `AgentEventsBand`): newest
     * first, capped at [AgentSettings.EVENTS_CAP], each with who emitted it
     * ([AgentSettings.eventEmitterLabel]). null = still loading.
     */
    val events: StateFlow<List<AgentEventRow>?> = combine(teamId, dbFlow) { team, db -> team to db }
        .flatMapLatest { (team, db) ->
            if (team == null || db == null) {
                flowOf(null)
            } else {
                combine(
                    db.eventDao().observeByTeam(team),
                    db.sessionDao().observeAll(),
                    db.userDao().observeAll(),
                ) { events, sessions, users ->
                    val titles = sessions.associate { it.id to it.title }
                    val names = users.associate { it.id to it }
                    events.take(AgentSettings.EVENTS_CAP).map { event ->
                        AgentEventRow(
                            id = event.id,
                            name = event.name,
                            emitter = AgentSettings.eventEmitterLabel(
                                event.emittedBy,
                                event.sessionId,
                                event.userId,
                                sessionTitle = { id -> titles[id] },
                                userName = { id -> com.exponential.app.ui.components.userDisplayName(names[id], id) },
                            ),
                            createdAt = event.createdAt,
                        )
                    }
                }
            }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The page's synced agent definition (null for `New agent` / while loading). */
    val agent: StateFlow<AgentDefinitionEntity?> = (
        agentId?.let { id ->
            dbFlow.scopedQuery<AgentDefinitionEntity?>(null) { it.agentDefinitionDao().observeById(id) }
        } ?: flowOf(null)
        ).flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** NEW-2: the caller's chat with the agent (the page's chat button
     *  opens it; #EXP-1990: a team agent's group chat); null = none yet. */
    val conversationId: StateFlow<String?> = combine(sessionRows, screenUserId, agent) { sessions, me, row ->
        agentId?.let { id -> SessionTree.agentChat(id, row?.groupChatId, sessions, me)?.id }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** Whether the caller owns the team (owner-only controls hide otherwise). */
    val isTeamOwner: StateFlow<Boolean> = combine(
        dbFlow,
        combine(agent, teamId) { row, selected -> row?.teamId ?: selected },
    ) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(emptyList()) else db.teamMemberDao().observeByTeam(team)
        }
        .combine(screenUserId) { members, userId ->
            userId != null && members.firstOrNull { it.userId == userId }?.role == DomainContract.teamRoleOwner
        }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** The agent's team's devices, offline ones too (#EXP-1849: the app
     *  agent slot lists the team-shared ones, offline ones disabled). */
    val teamDevices: StateFlow<List<SteerDevice>?> =
        // #EXP-2079 (agent-settings.json `assistant.chatTeams` DEVICES): an
        // Assistant's page lists its member's OWN machines, whatever teams
        // they are shared with (null = no team rule), no teammate's server.
        steerDeviceFlow(
            dbFlow,
            combine(agent, teamId) { row, selected -> if (row?.isAssistant == true) null else row?.teamId ?: selected },
            screenUserId,
        )
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), null)

    /** The Device row's pool (`runsOnRowCases`, web `deviceRows`): every
     *  device, online or not; the rows disable an offline one unless bound. */
    val devices: StateFlow<List<SteerDevice>?> = teamDevices

    /** #EXP-1661: the agent's team's skills (the Skills row's picker), by name. */
    val skills: StateFlow<List<com.exponential.app.domain.SkillOption>> =
        combine(dbFlow, combine(agent, teamId) { row, selected -> row?.teamId ?: selected }) { db, team -> db to team }
            .flatMapLatest { (db, team) ->
                if (db == null || team == null) {
                    flowOf(emptyList())
                } else {
                    db.skillDao().observeByTeam(team).map { rows ->
                        com.exponential.app.domain.sortSkills(rows.map { it.toSkillOption() })
                    }
                }
            }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1793 (agent-settings.json `mcpRow`): the agent's team's MCP
     *  servers (`mcpServers.list`, team list order), the MCP servers row's
     *  picker; a failed read = none. */
    val mcpServers: StateFlow<List<com.exponential.app.domain.McpServerOption>> =
        combine(agent, teamId) { row, selected -> row?.teamId?.takeIf { it.isNotEmpty() } ?: selected }
            .distinctUntilChanged()
            .mapLatest { team ->
                val accountId = screenAccountId.value
                if (team == null || accountId == null) {
                    emptyList()
                } else {
                    runCatching { mcpServersApi.list(accountId, team) }
                        .onFailure { if (it is CancellationException) throw it }
                        .getOrDefault(emptyList())
                }
            }
            .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1988 (`assistant.teamPicks`): one section of the Assistant's
     *  page per synced team of its member (switcher order, never the
     *  personal team): the team, the agent it edits ([AgentSettings.Assistant.pickAgent])
     *  and THAT team's skills and MCP servers. Empty for a team agent. */
    data class TeamPickSection(
        val teamId: String,
        val teamName: String,
        val agent: AgentDefinitionEntity?,
        val skills: List<com.exponential.app.domain.SkillOption>,
        val mcpServers: List<com.exponential.app.domain.McpServerOption>,
    )

    private val allAgentDefs = dbFlow.scopedQuery(emptyList<AgentDefinitionEntity>()) { it.agentDefinitionDao().observeAll() }
    private val syncedTeams = dbFlow.scopedQuery(emptyList<com.exponential.app.data.db.TeamEntity>()) { it.teamDao().observeAll() }

    /** Each synced team's MCP servers (`mcpServers.list` per team; a failed
     *  read = none), re-read when the team set changes. */
    private val teamMcpServers: kotlinx.coroutines.flow.Flow<Map<String, List<com.exponential.app.domain.McpServerOption>>> =
        combine(agent.map { it?.isAssistant == true }.distinctUntilChanged(), syncedTeams.map { rows -> rows.map { it.id } }.distinctUntilChanged()) { a, ids -> a to ids }
            .mapLatest { (isAssistant, ids) ->
                val accountId = screenAccountId.value
                if (!isAssistant || accountId == null) return@mapLatest emptyMap()
                ids.associateWith { team ->
                    runCatching { mcpServersApi.list(accountId, team) }
                        .onFailure { if (it is CancellationException) throw it }
                        .getOrDefault(emptyList())
                }
            }
            .onStart { emit(emptyMap()) }

    private val teamSkills: kotlinx.coroutines.flow.Flow<Map<String, List<com.exponential.app.domain.SkillOption>>> =
        combine(dbFlow, syncedTeams.map { rows -> rows.map { it.id } }.distinctUntilChanged()) { db, ids -> db to ids }
            .flatMapLatest { (db, ids) ->
                if (db == null || ids.isEmpty()) {
                    flowOf(emptyMap())
                } else {
                    combine(ids.map { team ->
                        db.skillDao().observeByTeam(team).map { rows ->
                            team to com.exponential.app.domain.sortSkills(rows.map { it.toSkillOption() })
                        }
                    }) { pairs -> pairs.toMap() }
                }
            }

    val teamPicks: StateFlow<List<TeamPickSection>> = combine(
        agent,
        allAgentDefs,
        syncedTeams,
        screenUserId,
        combine(teamSkills, teamMcpServers) { sk, mcp -> sk to mcp },
    ) { page, defs, teams, me, (skills, mcp) ->
        if (page == null || !page.isAssistant) return@combine emptyList()
        val teamIds = teams.map { it.id }
        val byId = defs.associateBy { it.id }
        teams.map { team ->
            val agentId = AgentSettings.Assistant.pickAgent(defs, team.id, teamIds, me, page.id, id = { it.id }) {
                AgentSettings.Assistant.TeamAgentLike(it.teamId, it.role, it.ownerId)
            }
            TeamPickSection(
                teamId = team.id,
                teamName = team.name,
                agent = agentId?.let { byId[it] ?: page.takeIf { p -> p.id == it } },
                skills = skills[team.id].orEmpty(),
                mcpServers = mcp[team.id].orEmpty(),
            )
        }
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #EXP-1988: a team section's pick: `agents.update {id: the section's
     *  agent, pickTeamId, skillIds | mcpServerIds: the team's new pick}`. */
    fun updateTeamPick(agentId: String, patch: UpdateAgentPatch) {
        write("save", "the agent") { accountId -> agentsApi.update(accountId, agentId, patch) }
    }

    private val _instructions = MutableStateFlow<String?>(null)
    /** The server-only instructions (`agents.get`); null = not loaded. */
    val instructions: StateFlow<String?> = _instructions

    /** #FEED-365 (agent-settings.json `repository`): the agent's repository
     *  id, server-only, read with the instructions (`agents.get`); null =
     *  none (a scratch dir). [repositoryKnown] = false until it answered. */
    private val _repositoryId = MutableStateFlow<String?>(null)
    val repositoryId: StateFlow<String?> = _repositoryId
    private val _repositoryKnown = MutableStateFlow(agentId == null)
    val repositoryKnown: StateFlow<Boolean> = _repositoryKnown

    /** #FEED-365: the Repository row's options, the agent's team's synced
     *  repositories sorted case-insensitively by `owner/name`. */
    val repositories: StateFlow<List<com.exponential.app.data.api.TeamRepo>> =
        combine(dbFlow, combine(agent, teamId) { row, selected -> row?.teamId?.takeIf { it.isNotEmpty() } ?: selected }) { db, team -> db to team }
            .flatMapLatest { (db, team) ->
                if (db == null || team == null) {
                    flowOf(emptyList())
                } else {
                    db.repositoryDao().observeByTeam(team).map { rows ->
                        rows.sortedBy { it.fullName.lowercase() }.map {
                            com.exponential.app.data.api.TeamRepo(id = it.id, fullName = it.fullName, isPrivate = it.private)
                        }
                    }
                }
            }
            .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    /** #FEED-365: an owner's pick (null = None) writes `agents.update
     *  {repositoryId}` at once; a refusal puts the previous pick back and toasts. */
    fun setRepository(next: String?) {
        val id = agentId ?: return
        if (!_repositoryKnown.value) return
        val previous = _repositoryId.value
        if (previous == next) return
        _repositoryId.value = next
        _failure.value = null
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            try {
                agentsApi.update(
                    accountId,
                    id,
                    if (next == null) UpdateAgentPatch(clearRepository = true) else UpdateAgentPatch(repositoryId = next),
                )
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (_repositoryId.value == next) _repositoryId.value = previous
                _failure.value = FailedAction("save", "the repository", trpcErrorMessage(t, ""))
            }
        }
    }

    // The last trigger write (its array + when), the base of the next one
    // until the synced row's `updated_at` passes it.
    private val lastWritten = MutableStateFlow<Pair<Long, List<AgentTrigger>>?>(null)

    /** The agent's readable triggers, stored order (the Triggers rows). */
    val triggers: StateFlow<List<AgentTrigger>> = combine(agent, lastWritten) { row, written ->
        triggerBase(row, written)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    private val _busy = MutableStateFlow(false)
    /** ONE write at a time (each trigger write replaces the whole array). */
    val busy: StateFlow<Boolean> = _busy

    private val _failure = MutableStateFlow<FailedAction?>(null)
    /** FEED-79: a refused write, raised once as an error toast. */
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }

    init {
        val id = agentId
        if (id != null) {
            viewModelScope.launch {
                val accountId = screenAccountId.value ?: return@launch
                runCatching { agentsApi.get(accountId, id) }
                    .onSuccess {
                        _instructions.value = it.instructions
                        _repositoryId.value = it.repositoryId
                        _repositoryKnown.value = true
                    }
                    .onFailure { if (it is CancellationException) throw it }
            }
        } else {
            _instructions.value = ""
        }
    }

    /** Field errors for the form ([AgentSettings.validateAgentForm]). */
    fun validate(name: String, deviceId: String?, instructions: String): List<AgentSettings.FormError> =
        AgentSettings.validateAgentForm(AgentSettings.Form(name, deviceId, instructions))

    /** `New agent` → `agents.create`; [onCreated] gets the new agent's id. */
    fun create(
        name: String,
        icon: String,
        color: String,
        deviceId: String,
        account: String?,
        instructions: String,
        triggers: List<AgentTrigger>,
        onCreated: (String) -> Unit,
        /** The picked login's agent (an account key's `<agent>:` half). */
        cli: String? = null,
        /** #EXP-1846: the Model row's pick (null = the CLI's default). */
        model: String? = null,
        /** #FEED-365: the Repository row's pick (null = none). */
        repositoryId: String? = null,
    ) {
        val team = teamId.value ?: return
        write("create", "the agent") { accountId ->
            val created = agentsApi.create(
                accountId,
                AgentCreateInput(
                    teamId = team,
                    name = name.trim(),
                    icon = icon,
                    color = color,
                    instructions = instructions,
                    triggers = kotlinx.serialization.json.JsonArray(triggers.map { it.toWireJson() }),
                    deviceId = deviceId,
                    cli = cli,
                    account = account,
                    model = model,
                    repositoryId = repositoryId,
                ),
            )
            onCreated(created.id)
        }
    }

    /** Owner-only patch of the page's agent (name, icon, color, device,
     *  account, model, instructions, sort order). */
    fun update(patch: UpdateAgentPatch, onDone: () -> Unit = {}) {
        val id = agentId ?: return
        write("save", "the agent") { accountId ->
            agentsApi.update(accountId, id, patch)
            patch.instructions?.let { _instructions.value = it }
            onDone()
        }
    }

    /** Owner-only, permanent (confirm with [AgentSettings.Copy.DELETE_CONFIRM]). */
    fun delete(onDeleted: () -> Unit) {
        val id = agentId ?: return
        write("delete", "the agent") { accountId ->
            agentsApi.delete(accountId, id)
            onDeleted()
        }
    }

    /** #EXP-1846: ONE whole-array trigger write ([AgentTriggersSection]):
     *  [build] maps the current triggers (each kept as stored, its `preset`
     *  included) to the next array; unreadable ones ride along unchanged. */
    fun writeTriggers(onDone: () -> Unit = {}, build: (List<AgentTrigger>) -> List<AgentTrigger>) {
        val id = agentId ?: return
        write("update", "the triggers") { accountId ->
            val next = build(triggers.value)
            val wire: List<JsonObject> = next.map { it.toWireJson() } +
                unreadableAgentTriggers(agent.value?.triggers)
            // #EXP-1850: every write names all four kinds (none is kept behind it).
            agentsApi.update(accountId, id, UpdateAgentPatch(triggers = wire, triggerKinds = TriggerWhen.KINDS))
            lastWritten.value = System.currentTimeMillis() to next
            onDone()
        }
    }

    private val _clipBusy = MutableStateFlow(false)
    /** #EXP-1847: a voice clip upload or removal in flight. */
    val clipBusy: StateFlow<Boolean> = _clipBusy

    /**
     * #EXP-1847 (agent-settings.json `voice`): one partial `agents.update
     * {voice}` (Language, Transcript, Wake phrase); never blocked by [busy]
     * (each key writes alone). A refusal toasts; the synced row stays.
     */
    fun saveVoice(patch: com.exponential.app.data.api.AgentVoicePatch, thing: String) {
        val id = agentId ?: return
        viewModelScope.launch {
            val accountId = screenAccountId.value ?: return@launch
            try {
                agentsApi.update(accountId, id, UpdateAgentPatch(voice = patch))
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction("save", thing, trpcErrorMessage(t, ""), retry = { saveVoice(patch, thing) })
            }
        }
    }

    /**
     * #EXP-1847 (`voice.clipUpload`): the picked file, refused up front when
     * too large or not a WAV (`copy.errors`, a toast), else one part `file`
     * to the clip route; the agents shape delivers `voice.clipId`.
     */
    fun uploadVoiceClip(uri: android.net.Uri) {
        val id = agentId ?: return
        if (_clipBusy.value) return
        _clipBusy.value = true
        viewModelScope.launch {
            val accountId = screenAccountId.value
            try {
                if (accountId == null) return@launch
                val (filename, type, size) = withContext(Dispatchers.IO) {
                    Triple(
                        com.exponential.app.ui.markdown.MarkdownMediaUtils.guessFilename(appContext, uri),
                        appContext.contentResolver.getType(uri),
                        com.exponential.app.ui.markdown.MarkdownMediaUtils.querySize(appContext, uri),
                    )
                }
                val refusal = com.exponential.app.domain.AgentVoiceSection.clipRefusal(type, filename, size)
                if (refusal != null) {
                    _failure.value = FailedAction("upload", CLIP_THING, refusal)
                    return@launch
                }
                val bytes = withContext(Dispatchers.IO) {
                    com.exponential.app.ui.markdown.MarkdownMediaUtils.readBytes(appContext, uri)
                }
                if (bytes == null) {
                    _failure.value = FailedAction("upload", CLIP_THING, "The file could not be read")
                    return@launch
                }
                if (bytes.size > com.exponential.app.domain.AgentVoiceSection.ClipUpload.MAX_BYTES) {
                    _failure.value = FailedAction("upload", CLIP_THING, com.exponential.app.domain.AgentVoiceSection.Copy.ERROR_CLIP_SIZE)
                    return@launch
                }
                uploads.uploadAgentVoiceClip(
                    accountId,
                    id,
                    bytes,
                    filename,
                    com.exponential.app.domain.AgentVoiceSection.clipContentType(type),
                )
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction("upload", CLIP_THING, trpcErrorMessage(t, ""), retry = { uploadVoiceClip(uri) })
            } finally {
                _clipBusy.value = false
            }
        }
    }

    /** #EXP-1847: Remove clip (no confirm): DELETE on the clip route. */
    fun removeVoiceClip() {
        val id = agentId ?: return
        if (_clipBusy.value) return
        _clipBusy.value = true
        viewModelScope.launch {
            val accountId = screenAccountId.value
            try {
                if (accountId != null) uploads.deleteAgentVoiceClip(accountId, id)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction("remove", CLIP_THING, trpcErrorMessage(t, ""), retry = { removeVoiceClip() })
            } finally {
                _clipBusy.value = false
            }
        }
    }

    private fun write(verb: String, thing: String, call: suspend (accountId: String) -> Unit) {
        if (_busy.value) return
        _busy.value = true
        _failure.value = null
        viewModelScope.launch {
            val accountId = screenAccountId.value
            try {
                if (accountId != null) call(accountId)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction(verb, thing, trpcErrorMessage(t, ""))
            } finally {
                _busy.value = false
            }
        }
    }
}

/**
 * The triggers a write builds on: the synced row's, unless the last write is
 * strictly newer than the row's `updated_at` (its Electric echo has not
 * landed yet — a whole-array replace built from the pre-write row would
 * silently revert it).
 */
internal fun triggerBase(row: AgentDefinitionEntity?, written: Pair<Long, List<AgentTrigger>>?): List<AgentTrigger> {
    val synced = parseAgentTriggers(row?.triggers)
    if (written == null) return synced
    val syncedMs = row?.updatedAt?.let { WireTimestamps.parseEpochMs(it) } ?: return written.second
    return if (syncedMs >= written.first) synced else written.second
}

/** NEW-2: one row of the Events band. */
data class AgentEventRow(
    val id: String,
    val name: String,
    /** Who emitted it (the session's title, the person, or the server). */
    val emitter: String,
    val createdAt: String,
)

private const val CLIP_THING = "the voice clip"
