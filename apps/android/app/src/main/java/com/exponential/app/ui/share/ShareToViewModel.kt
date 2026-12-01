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
) : ViewModel() {
    private val dbFlow = accountDatabaseFlow(auth, holder)

    /** share-targets.json: the Agents section = every agent the viewer sees
     *  in `orderedAgents` order (the Assistant first), the composer's row. */
    val shareTo: StateFlow<ShareToState> = combine(
        dbFlow.scopedQuery(emptyList()) { it.agentDefinitionDao().observeAll() },
        auth.userId,
    ) { agents, me ->
        val listed = SessionTree.listAgents(agents.map(SessionTree::agentDefinition), emptyList(), teamId = null, me = me)
        ShareToState(com.exponential.app.ui.agent.composerAgentRowState(listed, me, null).agents)
    }.flowOn(Dispatchers.Default).stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), ShareToState())
}
