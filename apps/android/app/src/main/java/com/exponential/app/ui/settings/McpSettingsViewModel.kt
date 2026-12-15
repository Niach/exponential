package com.exponential.app.ui.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.ARG_TEAM
import com.exponential.app.data.screenTeamFlow
import com.exponential.app.data.api.AppAccessList
import com.exponential.app.data.api.McpActivityList
import com.exponential.app.data.api.McpClientRow
import com.exponential.app.data.api.McpClientsList
import com.exponential.app.data.api.McpServerListRow
import com.exponential.app.data.api.McpServersApi
import com.exponential.app.data.api.McpSettingsApi
import com.exponential.app.data.api.McpToolDto
import com.exponential.app.data.api.trpcErrorMessage
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.domain.DomainContract
import com.exponential.app.ui.components.FailedAction
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.flowOn

/** An open team server row's tools (`toolsStateCases` `list`). */
sealed interface McpToolsLoad {
    data object Loading : McpToolsLoad
    data class Loaded(val tools: List<McpToolDto>) : McpToolsLoad
    data class Failed(val reason: String) : McpToolsLoad
}

// #VAPP-185 (fixtures/settings-mcp.json): Settings › MCP on a phone. Every
// section is a server-only read (web `mcp-settings-page.tsx` fetches the
// same tRPC routes); null = still loading (skeleton rows). Phones have no
// server add/edit: the rows + the member's own Connect (the web page's
// `?connect=` deep link, in the browser) / Disconnect.

@OptIn(ExperimentalCoroutinesApi::class)
@HiltViewModel
class McpSettingsViewModel @Inject constructor(
    savedStateHandle: androidx.lifecycle.SavedStateHandle,
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    private val servers: McpServersApi,
    private val api: McpSettingsApi,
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

    val isOwner: StateFlow<Boolean> = combine(dbFlow, screenTeam) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(emptyList()) else db.teamMemberDao().observeByTeam(team)
        }
        .combine(screenUserId) { members, userId ->
            userId != null && members.firstOrNull { it.userId == userId }?.role == DomainContract.teamRoleOwner
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), false)

    /** The team's slug (the web connect URL's path). */
    private val teamSlug: StateFlow<String?> = combine(dbFlow, screenTeam) { db, team -> db to team }
        .flatMapLatest { (db, team) ->
            if (db == null || team == null) flowOf(null) else db.teamDao().observeById(team).map { it?.slug }
        }
        .flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** The instance origin the built-in rows' URLs start with. */
    val instanceUrl: StateFlow<String?> = screenInstanceUrl

    private val _tools = MutableStateFlow<Map<String, McpToolsLoad>>(emptyMap())
    /** Per team server id: its listed tools (fetched on the row's first open). */
    val serverTools: StateFlow<Map<String, McpToolsLoad>> = _tools

    private val _servers = MutableStateFlow<List<McpServerListRow>?>(null)
    val serverRows: StateFlow<List<McpServerListRow>?> = _servers

    private val _scope = MutableStateFlow("mine")
    val scope: StateFlow<String> = _scope

    private val _clients = MutableStateFlow<McpClientsList?>(null)
    val clients: StateFlow<McpClientsList?> = _clients

    private val _access = MutableStateFlow<AppAccessList?>(null)
    val access: StateFlow<AppAccessList?> = _access

    private val _activity = MutableStateFlow<McpActivityList?>(null)
    val activity: StateFlow<McpActivityList?> = _activity

    private val _pending = MutableStateFlow<String?>(null)
    /** The server or client id a write is in flight for. */
    val pending: StateFlow<String?> = _pending

    private val _failure = MutableStateFlow<FailedAction?>(null)
    val failure: StateFlow<FailedAction?> = _failure

    fun clearFailure() {
        _failure.value = null
    }

    private fun ids(): Pair<String, String>? {
        val account = screenAccountId.value ?: return null
        val team = screenTeam.value ?: return null
        return account to team
    }

    /** The MCP page's reads (Servers, Clients, Access). */
    fun load() {
        val (account, team) = ids() ?: return
        viewModelScope.launch { _servers.value = quiet { servers.rows(account, team) } ?: emptyList() }
        loadClients()
        viewModelScope.launch { _access.value = quiet { api.appAccess(account, team) } }
    }

    fun loadActivity() {
        val (account, team) = ids() ?: return
        viewModelScope.launch { _activity.value = quiet { api.activity(account, team) } ?: McpActivityList() }
    }

    fun setScope(next: String) {
        if (next == _scope.value) return
        _scope.value = next
        _clients.value = null
        loadClients()
    }

    private fun loadClients() {
        val (account, team) = ids() ?: return
        val scope = _scope.value
        viewModelScope.launch { _clients.value = quiet { api.clients(account, team, scope) } ?: McpClientsList() }
    }

    fun revoke(client: McpClientRow) {
        val (account, team) = ids() ?: return
        val everyone = _scope.value == "everyone"
        _pending.value = client.clientId
        viewModelScope.launch {
            try {
                api.revokeClient(account, team, client.clientId, if (everyone) client.userId else null)
                loadClients()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction("revoke", "the client", trpcErrorMessage(t, "")) { revoke(client) }
            } finally {
                _pending.value = null
            }
        }
    }

    /** Owners pick a member's level; optimistic, rolled back on a refusal. */
    fun setLevel(appId: String, userId: String, level: String) {
        val account = screenAccountId.value ?: return
        val before = _access.value ?: return
        _access.value = before.copy(
            rows = before.rows.map { if (it.userId == userId) it.copy(levels = it.levels + (appId to level)) else it },
        )
        viewModelScope.launch {
            try {
                api.setAppAccess(account, appId, userId, level)
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _access.value = before
                _failure.value = FailedAction("save", "the access", trpcErrorMessage(t, "")) { setLevel(appId, userId, level) }
            }
        }
    }

    /** #FEED-242: owners pick the app's default level; optimistic, then the
     *  table re-reads (members without their own row follow it). */
    fun setDefaultLevel(appId: String, level: String) {
        val (account, team) = ids() ?: return
        val before = _access.value ?: return
        _access.value = before.copy(
            apps = before.apps.map { if (it.id == appId) it.copy(defaultAccess = level) else it },
        )
        viewModelScope.launch {
            try {
                api.setAppDefaultAccess(account, appId, level)
                quiet { api.appAccess(account, team) }?.let { _access.value = it }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _access.value = before
                _failure.value = FailedAction("save", "the access", trpcErrorMessage(t, "")) { setDefaultLevel(appId, level) }
            }
        }
    }

    fun disconnect(server: McpServerListRow) {
        val (account, team) = ids() ?: return
        _pending.value = server.id
        viewModelScope.launch {
            try {
                servers.disconnect(account, server.id)
                _servers.value = quiet { servers.rows(account, team) } ?: _servers.value
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                _failure.value = FailedAction("disconnect from", server.name, trpcErrorMessage(t, "")) { disconnect(server) }
            } finally {
                _pending.value = null
            }
        }
    }

    /** An open row's tools: fetched once (the server caches 5 minutes);
     *  [force] = the failure line's Retry. */
    fun loadTools(serverId: String, force: Boolean = false) {
        val account = screenAccountId.value ?: return
        val now = _tools.value[serverId]
        if (now is McpToolsLoad.Loading || (now != null && !force)) return
        _tools.value = _tools.value + (serverId to McpToolsLoad.Loading)
        viewModelScope.launch {
            val next = try {
                val answer = servers.tools(account, serverId)
                if (answer.ok && answer.tools != null) {
                    McpToolsLoad.Loaded(answer.tools)
                } else {
                    McpToolsLoad.Failed(answer.error ?: "unknown error")
                }
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                McpToolsLoad.Failed(trpcErrorMessage(t, "unknown error"))
            }
            _tools.value = _tools.value + (serverId to next)
        }
    }

    /** The web page's connect deep link: `?connect=<serverId>` runs the
     *  OAuth (or Set key) flow there, where the provider's consent lives. */
    fun connectUrl(server: McpServerListRow): String? {
        val origin = screenInstanceUrl.value?.trimEnd('/') ?: return null
        val slug = teamSlug.value ?: return null
        return "$origin/t/$slug/settings/mcp?connect=${server.id}"
    }

    private suspend fun <T> quiet(block: suspend () -> T): T? = try {
        block()
    } catch (t: Throwable) {
        if (t is CancellationException) throw t
        null
    }
}
