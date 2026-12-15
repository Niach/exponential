package com.exponential.app.ui.share

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.exponential.app.data.auth.AuthRepository
import com.exponential.app.data.db.DatabaseHolder
import com.exponential.app.data.db.accountDatabaseFlow
import com.exponential.app.data.db.scopedQuery
import com.exponential.app.domain.SessionTree
import dagger.hilt.android.lifecycle.HiltViewModel
import javax.inject.Inject
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.stateIn

/** EXP-1635: the Share to page's agent rows. */
data class ShareToState(val agents: List<SessionTree.AgentRow> = emptyList())

@HiltViewModel
class ShareToViewModel @Inject constructor(
    auth: AuthRepository,
    holder: DatabaseHolder,
    screenHandle: androidx.lifecycle.SavedStateHandle,
) : ViewModel() {
    /** #EXP-2782: the account this screen shows: its route's, else the default. */
    private val screenAccountId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenAccountId(auth, screenHandle)
    /** #EXP-2782: the viewer's userId on this screen's server. */
    private val screenUserId: kotlinx.coroutines.flow.StateFlow<String?> =
        com.exponential.app.data.auth.screenUserId(auth, screenAccountId)

    private val dbFlow = accountDatabaseFlow(screenAccountId, holder)

    /** share-targets.json: the Agents section = every agent the viewer sees
     *  in `orderedAgents` order (the Assistant first), the composer's row. */
    val shareTo: StateFlow<ShareToState> = combine(
        dbFlow.scopedQuery(emptyList()) { it.agentDefinitionDao().observeAll() },
        screenUserId,
    ) { agents, me ->
        val listed = SessionTree.listAgents(agents.map(SessionTree::agentDefinition), emptyList(), teamId = null, me = me)
        ShareToState(composerAgentRowState(listed, me, null).agents)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), ShareToState())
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
