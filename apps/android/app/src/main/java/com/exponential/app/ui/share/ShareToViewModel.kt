package com.exponential.app.ui.share

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.perAccountQuery
import com.exponential.app.domain.SessionTree
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.stateIn

/** EXP-1635: the Share to page's agent rows. */
data class ShareToState(val agents: List<SessionTree.AgentRow> = emptyList())

@HiltViewModel
class ShareToViewModel @Inject constructor(
    private val auth: AuthRepository,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account a route names (null = none: every server). */
    private val routeAccount: String? =
        screenHandle.get<String>(com.exponential.app.data.auth.SCREEN_ACCOUNT_KEY)?.takeIf { it.isNotBlank() }

    /** The server each listed agent lives on. */
    private val accounts = MutableStateFlow<Map<String, String>>(emptyMap())

    /** share-targets.json: the Agents section = every agent the viewer sees
     *  in `orderedAgents` order (the Assistant first), the composer's row.
     *  #EXP-2782 (no active account): every signed-in server's agents, each
     *  listed with that server's own viewer id, the default server first. */
    val shareTo: StateFlow<ShareToState> = combine(
        perAccountQuery(auth, holder) { it.agentDefinitionDao().observeAll() },
        auth.accounts,
        auth.defaultAccountId,
    ) { parts, rows, default ->
        val scoped = parts
            .filter { (id, _) -> routeAccount == null || id == routeAccount }
            .sortedBy { (id, _) -> if (id == default) 0 else 1 }
        val byAccount = scoped.map { (id, agents) ->
            val me = rows.firstOrNull { it.id == id }?.userId
            val listed = SessionTree.listAgents(agents.map(SessionTree::agentDefinition), emptyList(), teamId = null, me = me)
            id to composerAgentRowState(listed, me, null).agents
        }
        accounts.value = byAccount.flatMap { (id, agents) -> agents.map { it.agentId to id } }.toMap()
        ShareToState(byAccount.flatMap { it.second }.distinctBy { it.agentId })
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), ShareToState())

    /** #EXP-2782: the server an agent row lives on (null = the default / not an agent). */
    fun accountOf(agentId: String): String? = accounts.value[agentId]
}

/** The row's input: the launch data's [SessionTree.listAgents] rows (already
 *  filtered + Assistant first) in the domain shape. */
internal fun composerAgentRowState(
    agents: List<com.exponential.app.domain.SessionTree.AgentRow>,
    me: String?,
    picked: String?,
): com.exponential.app.domain.ComposerAgentRow.State<com.exponential.app.domain.SessionTree.AgentRow> {
    val order = agents.withIndex().associate { (i, a) -> a.agentId to i }
    return com.exponential.app.domain.ComposerAgentRow.composerAgentRow(agents, me, picked) { a ->
        com.exponential.app.domain.ComposerAgentRow.Agent(
            id = a.agentId,
            role = if (a.assistant) com.exponential.app.domain.DomainContract.agentRoleAssistant else com.exponential.app.domain.DomainContract.agentRoleAgent,
            // listAgents already dropped other members' Assistants.
            ownerId = if (a.assistant) me else null,
            name = a.name,
            sortOrder = order.getValue(a.agentId),
        )
    }
}
